//! `monday-cli`: a headless dev tool over `monday-core`. It runs the real
//! pipeline from a terminal, so models and the pipeline can be measured
//! without the UI.

mod logger;

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use monday_core::asr::{Parakeet, Transcriber};
use monday_core::audio::wav::Wav;
use monday_core::audio::{opus_file, playback};
use monday_core::capture::cpal::{self, CpalSource};
use monday_core::capture::replay::{Pace, ReplaySource};
use monday_core::data_dir::DataDir;
use monday_core::diarize::{self, Diarizer, Sortformer};
use monday_core::meeting::{MeetingId, MeetingState, Segment, SegmentId, Span, Speaker, Voice};
use monday_core::models::{self, Progress};
use monday_core::pipeline::{LocalModels, Models};
use monday_core::store::{Store, WordedSegment};
use monday_core::vad;
use monday_core::{Command, Config, Engine, Event};

const USAGE: &str = "\
Usage: monday-cli [--data-dir DIR] <command>

Commands:
  record [options]        Record the default mic and system audio, print live
                          segments, then the final labelled transcript.
                          Stops on Enter, at end of input, or after --seconds.
      --seconds N         Stop after N seconds
      --mic NAME          Use the first input device whose name contains NAME
      --system NAME       Capture this output device instead of the default
      --replay MIC SYSTEM Replay two WAV files instead of capturing
      --fast              With --replay: as fast as possible, not real time
  transcribe WAV [--diarize]
                          Transcribe a WAV file offline; --diarize also labels
                          remote speakers
  models status           Show which model files are installed
  models download         Download missing model files (about 1.1 GB)
  meetings                List meetings
  show ID                 Print a meeting's transcript
  finalise ID             Process an interrupted or failed meeting
  search TEXT             Search every transcript
  devices                 List audio devices
  play FILE [--device NAME]
                          Play a WAV or Opus file, for example into a
                          loopback device while recording
  help                    Show this message

The data folder defaults to %LOCALAPPDATA%\\Monday; MONDAY_DATA_DIR or
--data-dir overrides it. MONDAY_LOG sets the log level (default warn).";

type Result<T = ()> = std::result::Result<T, monday_core::BoxError>;

fn main() -> ExitCode {
    logger::init();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let root = take_value(&mut args, "--data-dir")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("MONDAY_DATA_DIR").map(PathBuf::from))
        .or_else(DataDir::default_root);
    let Some(root) = root else {
        eprintln!("error: no data folder; pass --data-dir");
        return ExitCode::FAILURE;
    };
    let data_dir = DataDir::new(root);
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["record", rest @ ..] => record(&data_dir, rest),
        ["transcribe", wav] => transcribe(&data_dir, Path::new(wav), false),
        ["transcribe", wav, "--diarize"] => transcribe(&data_dir, Path::new(wav), true),
        ["models", "status"] => {
            models_status(&data_dir);
            Ok(())
        }
        ["models", "download"] => models_download(&data_dir),
        ["meetings"] => meetings(&data_dir),
        ["show", id] => parse_id(id).and_then(|id| show(&data_dir, id)),
        ["finalise" | "finalize", id] => parse_id(id).and_then(|id| finalise(&data_dir, id)),
        ["search", query @ ..] => search(&data_dir, &query.join(" ")),
        ["devices"] => devices(),
        ["play", file] => play(Path::new(file), None),
        ["play", file, "--device", device] => play(Path::new(file), Some(device)),
        [] | ["help" | "-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Removes `--name VALUE` from `args` and returns the value.
fn take_value(args: &mut Vec<String>, name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name)?;
    args.remove(at);
    (at < args.len()).then(|| args.remove(at))
}

fn parse_id(text: &str) -> Result<MeetingId> {
    Ok(MeetingId::new(
        text.parse()
            .map_err(|_| format!("not a meeting id: {text}"))?,
    ))
}

struct RecordOptions {
    seconds: Option<f64>,
    capture: Capture,
}

enum Capture {
    Devices(CpalSource),
    Replay(ReplaySource),
}

fn parse_record(args: &[&str]) -> Result<RecordOptions> {
    let mut options = RecordOptions {
        seconds: None,
        capture: Capture::Devices(CpalSource::default()),
    };
    let mut devices = CpalSource::default();
    let mut replay: Option<(PathBuf, PathBuf)> = None;
    let mut fast = false;
    let mut rest = args.iter();
    while let Some(&arg) = rest.next() {
        let mut value = || rest.next().copied().ok_or(format!("{arg} needs a value"));
        match arg {
            "--seconds" => options.seconds = Some(value()?.parse()?),
            "--mic" => devices.mic = Some(value()?.to_owned()),
            "--system" => devices.system = Some(value()?.to_owned()),
            "--replay" => {
                let mic = PathBuf::from(value()?);
                replay = Some((mic, PathBuf::from(value()?)));
            }
            "--fast" => fast = true,
            other => return Err(format!("unknown option {other}").into()),
        }
    }
    options.capture = match replay {
        Some((mic, system)) => Capture::Replay(ReplaySource {
            mic,
            system,
            pace: if fast { Pace::Fast } else { Pace::RealTime },
        }),
        None => Capture::Devices(devices),
    };
    Ok(options)
}

fn record(data_dir: &DataDir, args: &[&str]) -> Result {
    let options = parse_record(args)?;
    let fast = matches!(&options.capture, Capture::Replay(r) if r.pace == Pace::Fast);
    let config = Config::new(data_dir.clone());
    let config = match options.capture {
        Capture::Devices(devices) => config.with_capture(devices),
        Capture::Replay(replay) => config.with_capture(replay),
    };
    let (engine, events) = Engine::start(config)?;
    let missing = engine.missing_models();
    if !missing.is_empty() {
        return Err(format!(
            "{} model file(s) missing; run `monday-cli models download` first",
            missing.len()
        )
        .into());
    }

    engine.send(Command::StartRecording)?;
    let meeting = match events.recv()? {
        Event::RecordingStarted { meeting } => meeting,
        Event::Error(error) => return Err(error.into()),
        other => return Err(format!("unexpected event {other:?}").into()),
    };
    eprintln!(
        "Recording meeting {meeting}. {}",
        stop_hint(options.seconds, fast)
    );
    let (stop_tx, stop_rx) = mpsc::channel();
    if !fast {
        let stdin_tx = stop_tx.clone();
        thread::spawn(move || {
            let _ = io::stdin().lock().read_line(&mut String::new());
            let _ = stdin_tx.send(());
        });
    }
    if fast {
        let _ = stop_tx.send(());
    }
    let deadline = options
        .seconds
        .map(|s| Instant::now() + Duration::from_secs_f64(s));

    // Print live events until asked to stop, then until processing ends.
    let mut stopping = false;
    loop {
        if !stopping {
            let now_due = deadline.is_some_and(|d| Instant::now() >= d);
            if now_due || stop_rx.try_recv().is_ok() {
                stopping = true;
                engine.send(Command::StopRecording)?;
            }
        }
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Segment(segment)) => print_live(&segment),
            Ok(Event::RecordingStopped { .. }) => {
                eprintln!("Stopped. Finishing transcription and diarizing…");
            }
            Ok(Event::Processing { progress, .. }) => {
                eprint!("\rProcessing {:>3.0}%", progress * 100.0);
                let _ = io::stderr().flush();
            }
            Ok(Event::MeetingReady { .. }) => {
                eprintln!("\rProcessing 100%");
                break;
            }
            Ok(Event::MeetingFailed { error, .. }) => {
                return Err(
                    format!("processing failed: {error}; retry with `finalise {meeting}`").into(),
                );
            }
            Ok(Event::Notice(notice)) => eprintln!("note: {notice}"),
            Ok(Event::Error(error)) => eprintln!("error: {error}"),
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the engine stopped".into()),
        }
    }
    println!();
    print_meeting(engine.store(), meeting)?;
    engine.shutdown().map_err(|_| "engine thread panicked")?;
    Ok(())
}

fn stop_hint(seconds: Option<f64>, fast: bool) -> String {
    match (fast, seconds) {
        (true, _) => "Replaying as fast as possible.".into(),
        (false, Some(s)) => format!("Stopping after {s} s, or press Enter."),
        (false, None) => "Press Enter to stop.".into(),
    }
}

fn clock(at: Duration) -> String {
    let secs = at.as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn print_live(segment: &Segment) {
    let who = match segment.voice {
        Voice::Me => "Me",
        Voice::Remote(_) => "Remote",
    };
    println!("[{}] {who}: {}", clock(segment.span.start), segment.text);
}

fn speaker_name(speakers: &[Speaker], voice: Voice) -> String {
    match voice {
        Voice::Me => "Me".into(),
        Voice::Remote(None) => "Unknown".into(),
        Voice::Remote(Some(id)) => speakers.iter().find(|s| s.id == id).map_or_else(
            || "Unknown".into(),
            |s| {
                s.name
                    .clone()
                    .unwrap_or_else(|| format!("Speaker {}", s.ordinal))
            },
        ),
    }
}

fn print_meeting(store: &Store, meeting: MeetingId) -> Result {
    let found = store.meeting(meeting)?.ok_or("no such meeting")?;
    let speakers = store.speakers(meeting)?;
    println!(
        "Meeting {meeting}{} ({})",
        found.title.map(|t| format!(": {t}")).unwrap_or_default(),
        state_name(&found.state)
    );
    for segment in store.transcript(meeting)? {
        println!(
            "[{}] {}: {}",
            clock(segment.span.start),
            speaker_name(&speakers, segment.voice),
            segment.text
        );
    }
    Ok(())
}

fn state_name(state: &MeetingState) -> String {
    match state {
        MeetingState::Recording => "recording".into(),
        MeetingState::Interrupted => "interrupted".into(),
        MeetingState::Processing { .. } => "processing".into(),
        MeetingState::Ready { .. } => "ready".into(),
        MeetingState::Failed { error, .. } => format!("failed: {error}"),
    }
}

/// Offline transcription of a WAV file, without the engine or the store.
fn transcribe(data_dir: &DataDir, path: &Path, diarize: bool) -> Result {
    let models = LocalModels {
        dir: data_dir.models(),
    };
    if !models.missing().is_empty() {
        return Err("models missing; run `monday-cli models download` first".into());
    }
    let audio = Wav::read(path)?.mono(vad::RATE);
    let mut chunker = models.vad(monday_core::meeting::Source::System)?;
    let mut chunks = chunker.feed(&audio)?;
    chunks.extend(chunker.flush()?);
    let mut transcriber = Parakeet::load(&models.dir)?;
    let started = Instant::now();
    let mut segments = Vec::new();
    for (n, chunk) in chunks.iter().enumerate() {
        let transcript = transcriber.transcribe(chunk)?;
        if transcript.text.is_empty() {
            continue;
        }
        let span = match (transcript.words.first(), transcript.words.last()) {
            (Some(a), Some(b)) => Span::between(a.span.start, b.span.end()),
            _ => Span::between(chunk.start, chunk.start),
        };
        if !diarize {
            println!("[{}] {}", clock(span.start), transcript.text);
        }
        segments.push(WordedSegment {
            id: SegmentId::new(n as u64),
            span,
            text: transcript.text,
            words: transcript.words,
        });
    }
    #[expect(clippy::cast_precision_loss, reason = "a ratio")]
    let seconds = audio.len() as f64 / f64::from(vad::RATE);
    eprintln!(
        "{} chunks, {:.1} s of audio, transcribed in {:.1} s (RTF {:.3})",
        chunks.len(),
        seconds,
        started.elapsed().as_secs_f64(),
        started.elapsed().as_secs_f64() / seconds
    );
    if diarize {
        let mut diarizer = Sortformer::load(&models.dir)?;
        let mut turns = Vec::new();
        for block in audio.chunks(160_000) {
            turns.extend(diarizer.feed(block)?);
        }
        turns.extend(diarizer.flush()?);
        let turns = diarize::merge_turns(turns);
        for relabel in diarize::attach(&segments, &turns) {
            match relabel {
                monday_core::store::Relabel::Whole { segment, speaker } => {
                    let found = &segments[usize::try_from(segment.get())?];
                    println!(
                        "[{}] {}: {}",
                        clock(found.span.start),
                        speaker_label(speaker),
                        found.text
                    );
                }
                monday_core::store::Relabel::Split { pieces, .. } => {
                    for (speaker, words) in pieces {
                        println!(
                            "[{}] {}: {}",
                            clock(words[0].span.start),
                            speaker_label(speaker),
                            monday_core::store::join_words(&words)
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

fn speaker_label(speaker: Option<std::num::NonZeroU32>) -> String {
    speaker.map_or_else(|| "Unknown".into(), |n| format!("Speaker {n}"))
}

fn models_status(data_dir: &DataDir) {
    let dir = data_dir.models();
    println!("Models folder: {}", dir.display());
    for file in models::MANIFEST {
        let state = if file.is_installed(&dir) {
            "installed"
        } else {
            "missing"
        };
        println!(
            "  {state:9} {:>11} bytes  {}  ({})",
            file.size, file.path, file.credit
        );
    }
}

fn models_download(data_dir: &DataDir) -> Result {
    let dir = data_dir.models();
    let missing = models::missing(&dir);
    if missing.is_empty() {
        println!("All models are installed in {}", dir.display());
        return Ok(());
    }
    let mut last = Instant::now();
    #[expect(clippy::cast_precision_loss, reason = "megabytes for display")]
    let mb = |bytes: u64| bytes as f64 / 1_000_000.0;
    models::download(
        &dir,
        &missing,
        &AtomicBool::new(false),
        &mut |p: Progress| {
            if last.elapsed() >= Duration::from_millis(500) || p.done == p.total {
                last = Instant::now();
                eprint!(
                    "\rDownloading: {:.0} / {:.0} MB ({:.0}%)",
                    mb(p.done),
                    mb(p.total),
                    p.fraction() * 100.0
                );
                let _ = io::stderr().flush();
            }
        },
    )?;
    eprintln!();
    println!("All models are installed and verified in {}", dir.display());
    Ok(())
}

fn meetings(data_dir: &DataDir) -> Result {
    let store = Store::open(data_dir)?;
    for meeting in store.meetings()? {
        let started: chrono_free::Utc = meeting.started_at.into();
        println!(
            "{:>4}  {}  {:12}  {}",
            meeting.id,
            started,
            state_name(&meeting.state),
            meeting.title.unwrap_or_default()
        );
    }
    Ok(())
}

fn show(data_dir: &DataDir, meeting: MeetingId) -> Result {
    print_meeting(&Store::open(data_dir)?, meeting)
}

fn finalise(data_dir: &DataDir, meeting: MeetingId) -> Result {
    let (engine, events) = Engine::start(Config::new(data_dir.clone()))?;
    engine.send(Command::ProcessMeeting(meeting))?;
    wait_ready(&events, meeting)?;
    print_meeting(engine.store(), meeting)?;
    engine.shutdown().map_err(|_| "engine thread panicked")?;
    Ok(())
}

fn wait_ready(events: &Receiver<Event>, meeting: MeetingId) -> Result {
    for event in events {
        match event {
            Event::Processing { progress, .. } => {
                eprint!("\rProcessing {:>3.0}%", progress * 100.0);
                let _ = io::stderr().flush();
            }
            Event::MeetingReady { meeting: m } if m == meeting => {
                eprintln!("\rProcessing 100%");
                return Ok(());
            }
            Event::MeetingFailed { error, .. } => return Err(error.into()),
            Event::Error(error) => return Err(error.into()),
            _ => {}
        }
    }
    Err("the engine stopped".into())
}

fn search(data_dir: &DataDir, query: &str) -> Result {
    let store = Store::open(data_dir)?;
    for hit in store.search(query, 50)? {
        println!(
            "meeting {:>4} [{}] {}",
            hit.meeting,
            clock(hit.start),
            hit.snippet
        );
    }
    Ok(())
}

fn play(path: &Path, device: Option<&str>) -> Result {
    let opus = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"));
    let (samples, rate, channels) = if opus {
        let decoded = opus_file::read_all(path)?;
        (decoded.samples, opus_file::RATE, decoded.channels)
    } else {
        let wav = Wav::read(path)?;
        (wav.samples, wav.sample_rate, wav.channels)
    };
    let started = Instant::now();
    let playback = playback::play(&samples, rate, channels, device)?;
    eprintln!(
        "Playing {} (started at {:?} after launch)",
        path.display(),
        started.elapsed()
    );
    while !playback.is_finished() {
        thread::sleep(Duration::from_millis(50));
    }
    // Let the device drain its last buffer.
    thread::sleep(Duration::from_millis(200));
    Ok(())
}

fn devices() -> Result {
    for device in cpal::devices()? {
        println!("{device}");
    }
    Ok(())
}

/// UTC timestamps for listings, without a date crate.
mod chrono_free {
    use std::fmt;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub struct Utc(u64);

    impl From<SystemTime> for Utc {
        fn from(time: SystemTime) -> Self {
            Self(time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
        }
    }

    impl fmt::Display for Utc {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            // Civil date from days since 1970 (Howard Hinnant's algorithm).
            let days = i64::try_from(self.0 / 86_400).unwrap_or(0);
            let secs = self.0 % 86_400;
            let z = days + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z.rem_euclid(146_097);
            let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let month = if mp < 10 { mp + 3 } else { mp - 9 };
            let year = yoe + era * 400 + i64::from(month <= 2);
            write!(
                f,
                "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
                secs / 3_600,
                secs % 3_600 / 60
            )
        }
    }
}
