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

use monday_core::Compute;
use monday_core::audio::timeline::frames_to_duration;
use monday_core::audio::wav::Wav;
use monday_core::audio::{opus_file, playback};
use monday_core::capture::cpal::{self, CpalSource};
use monday_core::capture::replay::{Pace, ReplaySource};
use monday_core::cleanup::{Style, Task};
use monday_core::data_dir::DataDir;
use monday_core::diarize::{self, Diarizer, Sortformer};
use monday_core::meeting::{
    MeetingId, MeetingState, Segment, SegmentId, Span, Voice, format_local,
};
use monday_core::models::{self, CleanupModel, Pack, Progress, SpeechEngine, SpeechModel};
use monday_core::notes::harness::{self, Harness};
use monday_core::notes::{self, NoteKind, Provider, TemplateId};
use monday_core::pipeline::{LocalModels, Models};
use monday_core::redo::Redo;
use monday_core::search::Query;
use monday_core::store::{Place, Store, WordedSegment};
use monday_core::transcript::{Format, Loaded, voice_name};
use monday_core::vad;
use monday_core::{Command, Config, Engine, Event};

const USAGE: &str = "\
Usage: monday-cli [--data-dir DIR] [--gpu] [--speech MODEL] <command>

--speech picks the speech model: parakeet-ultra (the default), parakeet-v3,
parakeet-v2 or orukeet. A build with --features transcribe also has cohere-v2,
cohere-v2-nano, parakeet-110m, moonshine-base, whisper-large-v3-turbo,
whisper-large-v3, whisper-small and whisper-base.

Commands:
  record [options]        Record the default mic and system audio, print live
                          segments, then the final labelled transcript.
                          Stops on Enter, at end of input, or after --seconds.
      --seconds N         Stop after N seconds
      --mic NAME          Use the input device named NAME (or containing it)
      --system NAME       Capture this output device instead of the default
      --replay MIC SYSTEM Replay two WAV files instead of capturing
      --fast              With --replay: as fast as possible, not real time
  import FILE             Import an audio file (WAV, MP3, M4A/AAC, FLAC, Ogg
                          or Opus) as a meeting, then print its transcript.
                          Press Enter to cancel.
  transcribe WAV [--diarize]
                          Transcribe a WAV file offline; --diarize also labels
                          remote speakers
  models status           Show each model and the shared model files
  models download [MODEL] Download what MODEL (or --speech, or the default)
                          still needs. The first speech model also brings
                          0.4 GB that they all share. The dictation cleanup
                          models are s1-mini, cleanup1, qwen2b and
                          qwen4b
  models delete MODEL     Delete a speech or cleanup model's files
  meetings                List meetings
  tags                    List tags and how many meetings have each
  tag ID TAG              Tag a meeting, such as with a project or client
  untag ID TAG            Take a tag off a meeting
  show ID                 Print a meeting's transcript
  export ID [--text] [--out FILE]
                          Export a meeting with speaker names and times, as
                          Markdown or, with --text, plain text. Prints it,
                          or writes FILE (a .txt FILE is plain text)
  notes ID PROVIDER [--model NAME] [--url URL] [--prompt FILE]
                          Write a ready meeting's notes and print them.
                          PROVIDER is ollama (needs --model), claude or
                          codex; claude and codex send the transcript to
                          Anthropic or OpenAI. --url is where Ollama listens.
                          --prompt uses FILE instead of the general template
  rewrite PROVIDER INSTRUCTION [--model NAME] [--url URL]
                          Rewrite the text on stdin as INSTRUCTION asks, as
                          command mode does, and print it with the time it
                          took. PROVIDER and the options are as for notes;
                          claude and codex send the text to Anthropic or
                          OpenAI
  finalise ID             Process an interrupted or failed meeting
  retranscribe ID [FROM TO]
                          Transcribe a ready meeting again with --speech:
                          all of it, or the lines between FROM and TO
                          seconds. Speakers and their names are kept
  detect-speakers ID [FROM TO]
                          Detect who spoke again in a ready meeting, all of
                          it or between FROM and TO seconds. Speakers who
                          match the old ones keep their names
  search TEXT             Search every title, transcript and note. A word
                          matches words that start with it; \"a phrase\"
                          matches whole words. Filters: tag:NAME,
                          speaker:NAME (me is the microphone), from:DATE
                          and to:DATE (2026, 2026-03 or 2026-03-15). Quote
                          a value with spaces: speaker:\"Ada Lovelace\"
  cleanup TEXT [--model M] [--styling S] [--structure S] [--context C]
                          Tidy dictated TEXT as dictation cleanup does.
                          Model: s1-mini (default), cleanup1, qwen2b or
                          qwen4b.
                          Styling: casual, semi-casual, semi-formal
                          (default) or formal. Structure: prose or lists
                          (default). Context: general (default) or email.
                          Needs `models download MODEL` and a build with
                          --features cleanup
                          --instructions TEXT follows TEXT instead of
                          tidying, which needs a qwen model
  write PROVIDER TEXT [--thinking LEVEL]
                          The same, but by a provider: ollama, claude, codex
                          or gemini, with the options of notes and cleanup.
                          LEVEL is low, medium or high
  harnesses               Say whether claude, codex and gemini are ready, and
                          list their models
  devices                 List audio devices
  play FILE [--device NAME]
                          Play a WAV or Opus file, for example into a
                          loopback device while recording
  help                    Show this message

The data folder defaults to %LOCALAPPDATA%\\Monday; MONDAY_DATA_DIR or
--data-dir overrides it. --gpu runs speech and diarization on the graphics
card (DirectML, Windows only). MONDAY_LOG sets the log level (default warn).";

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
    if let Err(error) = models::move_old_folders(&data_dir.models()) {
        eprintln!("warning: could not move old model folders: {error}");
    }
    let compute = if take_flag(&mut args, "--gpu") {
        if let Err(problem) = monday_core::gpu_ready() {
            eprintln!("warning: --gpu: {problem}; using the CPU");
        }
        Compute::Gpu
    } else {
        Compute::Cpu
    };
    let options =
        speech_option(&mut args).and_then(|speech| Ok((speech, cleanup_options(&mut args)?)));
    let (speech, tidy) = match options {
        Ok(options) => options,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result =
        match words.as_slice() {
            ["record", rest @ ..] => record(&data_dir, speech, compute, rest),
            ["import", file] => import(&data_dir, speech, compute, Path::new(file)),
            ["transcribe", wav] => transcribe(&data_dir, speech, compute, Path::new(wav), false),
            ["transcribe", wav, "--diarize"] => {
                transcribe(&data_dir, speech, compute, Path::new(wav), true)
            }
            ["models", "status"] => {
                models_status(&data_dir);
                Ok(())
            }
            ["models", "download"] => models_download(&data_dir, speech.into()),
            ["models", "download", model] => model
                .parse()
                .map_err(Into::into)
                .and_then(|m| models_download(&data_dir, m)),
            ["models", "delete", model] => model.parse().map_err(Into::into).and_then(|m: Pack| {
                m.delete(&data_dir.models())?;
                println!("Deleted {m}");
                Ok(())
            }),
            ["meetings"] => meetings(&data_dir),
            ["tags"] => tags(&data_dir),
            ["tag", id, tag @ ..] if !tag.is_empty() => parse_id(id)
                .and_then(|id| Ok(Store::open(&data_dir)?.tag_meeting(id, &tag.join(" "))?)),
            ["untag", id, tag @ ..] if !tag.is_empty() => parse_id(id)
                .and_then(|id| Ok(Store::open(&data_dir)?.untag_meeting(id, &tag.join(" "))?)),
            ["show", id] => parse_id(id).and_then(|id| show(&data_dir, id)),
            ["export", id, rest @ ..] => parse_id(id).and_then(|id| export(&data_dir, id, rest)),
            ["notes", id, provider, rest @ ..] => {
                parse_id(id).and_then(|id| write_notes(&data_dir, id, provider, rest))
            }
            ["rewrite", provider, rest @ ..] => rewrite(provider, rest),
            ["finalise" | "finalize", id] => {
                parse_id(id).and_then(|id| finalise(&data_dir, speech, compute, id))
            }
            [redo @ ("retranscribe" | "detect-speakers"), id, range @ ..] => parse_id(id)
                .and_then(|id| redo_meeting(&data_dir, speech, compute, id, redo, range)),
            ["search", query @ ..] => search(&data_dir, &query.join(" ")),
            ["cleanup", text @ ..] if !text.is_empty() => {
                cleanup(&data_dir, &text.join(" "), tidy.0, &tidy.1)
            }
            ["write", provider, rest @ ..] => write(provider, rest, &tidy.1),
            ["harnesses"] => {
                harnesses();
                Ok(())
            }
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

/// Reads `--speech`, or the default model.
fn speech_option(args: &mut Vec<String>) -> Result<SpeechModel> {
    take_value(args, "--speech").map_or_else(|| Ok(SpeechModel::default()), |id| Ok(id.parse()?))
}

/// Removes `--name` from `args` and says whether it was there.
fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    let at = args.iter().position(|a| a == name);
    at.inspect(|&at| {
        args.remove(at);
    })
    .is_some()
}

/// The engine's settings, with `speech` on `compute`.
fn engine_config(data_dir: &DataDir, speech: SpeechModel, compute: Compute) -> Config {
    Config::new(data_dir.clone())
        .with_speech(speech)
        .with_compute(compute)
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

fn parse_seconds(text: &str) -> Result<Duration> {
    text.parse::<f64>()
        .ok()
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
        .ok_or_else(|| format!("not a number of seconds: {text}").into())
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

fn record(data_dir: &DataDir, speech: SpeechModel, compute: Compute, args: &[&str]) -> Result {
    let options = parse_record(args)?;
    let fast = matches!(&options.capture, Capture::Replay(r) if r.pace == Pace::Fast);
    let config = engine_config(data_dir, speech, compute);
    let config = match options.capture {
        Capture::Devices(devices) => config.with_capture(devices),
        Capture::Replay(replay) => config.with_capture(replay),
    };
    let (engine, events) = Engine::start(config)?;
    let missing = engine.missing_models(speech.into());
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

/// Imports a file through the engine, as the desktop does (#16).
fn import(data_dir: &DataDir, speech: SpeechModel, compute: Compute, file: &Path) -> Result {
    let (engine, events) = Engine::start(engine_config(data_dir, speech, compute))?;
    if !engine.missing_models(speech.into()).is_empty() {
        return Err("models missing; run `monday-cli models download` first".into());
    }
    engine.send(Command::ImportFile(file.to_owned()))?;
    eprintln!("Importing {}. Press Enter to cancel.", file.display());
    // Only a typed line cancels; the end of input (a script) does not.
    let (cancel_tx, cancel_rx) = mpsc::channel();
    thread::spawn(move || {
        if io::stdin()
            .lock()
            .read_line(&mut String::new())
            .is_ok_and(|n| n > 0)
        {
            let _ = cancel_tx.send(());
        }
    });
    let progress = |what: &str, fraction: f32| {
        eprint!("\r{what} {:>3.0}%", fraction * 100.0);
        let _ = io::stderr().flush();
    };
    // Meetings left processing by an earlier run are processed meanwhile;
    // only the import's own meeting counts.
    let mut ours = None;
    let meeting = loop {
        if cancel_rx.try_recv().is_ok() {
            engine.send(Command::CancelImport)?;
        }
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Importing { progress: p, .. }) => progress("Transcribing", p),
            Ok(Event::Imported { meeting }) => {
                ours = Some(meeting);
                progress("Transcribing", 1.0);
                eprintln!(" (meeting {meeting})");
            }
            Ok(Event::Processing {
                meeting,
                progress: p,
            }) if ours == Some(meeting) => {
                progress("Separating speakers", p);
            }
            Ok(Event::MeetingReady { meeting }) if ours == Some(meeting) => {
                progress("Separating speakers", 1.0);
                eprintln!();
                break meeting;
            }
            Ok(Event::MeetingFailed { meeting, error }) if ours == Some(meeting) => {
                return Err(
                    format!("processing failed: {error}; retry with `finalise {meeting}`").into(),
                );
            }
            Ok(Event::ImportCancelled) => {
                eprintln!("\nCancelled; nothing was kept.");
                engine.shutdown().map_err(|_| "engine thread panicked")?;
                return Ok(());
            }
            Ok(Event::ImportFailed { error }) => return Err(error.into()),
            Ok(Event::Error(error)) => return Err(error.into()),
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("the engine stopped".into()),
        }
    };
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
            voice_name(&speakers, segment.voice),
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
fn transcribe(
    data_dir: &DataDir,
    speech: SpeechModel,
    compute: Compute,
    path: &Path,
    diarize: bool,
) -> Result {
    let models = LocalModels {
        dir: data_dir.models(),
    };
    if !models.missing(speech.into()).is_empty() {
        return Err("models missing; run `monday-cli models download` first".into());
    }
    let audio = Wav::read(path)?.mono(vad::RATE);
    let mut chunker = models.vad(monday_core::meeting::Source::System)?;
    let mut chunks = chunker.feed(&audio)?;
    chunks.extend(chunker.flush()?);
    let mut transcriber = models.transcriber(speech, compute)?;
    eprintln!("Speech model: {speech}");
    let started = Instant::now();
    let mut segments = Vec::new();
    for chunk in &chunks {
        let transcript = transcriber.transcribe(chunk)?;
        if transcript.text.is_empty() {
            continue;
        }
        let span = if let [first, ..] = &transcript.words[..] {
            let last = transcript.words.last().unwrap_or(first);
            Span::between(first.span.start, last.span.end())
        } else {
            // A model without word times: the whole chunk.
            Span {
                start: chunk.start,
                len: frames_to_duration(chunk.samples.len() as u64, vad::RATE),
            }
        };
        if !diarize {
            println!("[{}] {}", clock(span.start), transcript.text);
        }
        segments.push(WordedSegment {
            // Its place in the list, which the speakers are matched by.
            id: SegmentId::new(segments.len() as u64),
            span,
            text: transcript.text,
            words: transcript.words,
            edited: false,
        });
    }
    #[expect(clippy::cast_precision_loss, reason = "a ratio")]
    let seconds = audio.len() as f64 / f64::from(vad::RATE);
    // A model that fails to load on the GPU says so in the log.
    let on = if speech.spec().engine == SpeechEngine::Onnx
        && compute == Compute::Gpu
        && monday_core::gpu_ready().is_ok()
    {
        "GPU"
    } else {
        "CPU"
    };
    eprintln!(
        "{} chunks, {:.1} s of audio, transcribed on the {on} in {:.1} s (RTF {:.3})",
        chunks.len(),
        seconds,
        started.elapsed().as_secs_f64(),
        started.elapsed().as_secs_f64() / seconds
    );
    if diarize {
        let mut diarizer = Sortformer::load(&models.dir, compute)?;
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

/// "670 MB", or "1.4 GB" from a gigabyte up.
fn file_size(bytes: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "for display")]
    let megabytes = (bytes as f64 / 1_000_000.0).round();
    if megabytes < 1000.0 {
        format!("{megabytes} MB")
    } else {
        format!("{:.1} GB", megabytes / 1000.0)
    }
}

fn models_status(data_dir: &DataDir) {
    let dir = data_dir.models();
    let state = |installed: bool| if installed { "installed" } else { "missing" };
    println!("Models folder: {}", dir.display());
    println!("Speech models:");
    for speech in SpeechModel::available() {
        let installed = speech.files().iter().all(|f| f.is_installed(&dir));
        println!(
            "  {:9} {:22} {:>6}  {:21}  ({})",
            state(installed),
            speech.id(),
            file_size(speech.size()),
            speech.spec().languages,
            speech.files()[0].credit
        );
    }
    println!("Shared by every speech model:");
    for file in models::SHARED {
        println!(
            "  {:9} {:>11} bytes  {}  ({})",
            state(file.is_installed(&dir)),
            file.size,
            file.path,
            file.credit
        );
    }
    println!("Dictation cleanup:");
    for cleanup in CleanupModel::ALL {
        let file = cleanup.file();
        println!(
            "  {:9} {:22} {:>6}  {:21}  ({})",
            state(file.is_installed(&dir)),
            cleanup.id(),
            file_size(file.size),
            cleanup.spec().languages,
            file.credit
        );
    }
}

fn models_download(data_dir: &DataDir, pack: Pack) -> Result {
    let dir = data_dir.models();
    let missing = models::missing(&dir, pack);
    if missing.is_empty() {
        println!("{pack} is installed in {}", dir.display());
        return Ok(());
    }
    let mut last = Instant::now();
    models::download(
        &dir,
        &missing,
        &AtomicBool::new(false),
        &mut |p: Progress| {
            if last.elapsed() >= Duration::from_millis(500) || p.done == p.total {
                last = Instant::now();
                eprint!(
                    // Spaces, to cover a longer line before it.
                    "\rDownloading {pack}: {} / {} ({:.0}%)  ",
                    file_size(p.done),
                    file_size(p.total),
                    p.fraction() * 100.0
                );
                let _ = io::stderr().flush();
            }
        },
    )?;
    eprintln!();
    println!("{pack} is installed and verified in {}", dir.display());
    Ok(())
}

fn meetings(data_dir: &DataDir) -> Result {
    let store = Store::open(data_dir)?;
    for meeting in store.meetings()? {
        println!(
            "{:>4}  {}  {:12}  {}",
            meeting.id,
            format_local(meeting.started_at),
            state_name(&meeting.state),
            meeting.title.unwrap_or_default()
        );
        if !meeting.tags.is_empty() {
            println!("      tags: {}", meeting.tags.join(", "));
        }
    }
    Ok(())
}

fn tags(data_dir: &DataDir) -> Result {
    for (tag, count) in Store::open(data_dir)?.tags()? {
        println!("{count:>4}  {tag}");
    }
    Ok(())
}

fn show(data_dir: &DataDir, meeting: MeetingId) -> Result {
    print_meeting(&Store::open(data_dir)?, meeting)
}

/// Prints a meeting as Markdown or text, or writes it to a file.
fn export(data_dir: &DataDir, meeting: MeetingId, args: &[&str]) -> Result {
    let mut text = false;
    let mut out = None;
    let mut rest = args.iter();
    while let Some(&arg) = rest.next() {
        match arg {
            "--text" => text = true,
            "--out" => out = Some(PathBuf::from(rest.next().ok_or("--out needs a file")?)),
            other => return Err(format!("unknown option {other}").into()),
        }
    }
    let format = match &out {
        _ if text => Format::Text,
        Some(path) => Format::for_path(path),
        None => Format::Markdown,
    };
    let loaded = Loaded::load(&Store::open(data_dir)?, meeting)?;
    let rendered = loaded.transcript().render(format);
    match out {
        Some(path) => {
            std::fs::write(&path, rendered)?;
            eprintln!("Wrote {}", path.display());
        }
        None => print!("{rendered}"),
    }
    Ok(())
}

/// The provider named, with its `--model` and `--url` options taken from
/// `args`. Returns the arguments left over.
fn provider<'a>(name: &str, args: &[&'a str]) -> Result<(Provider, Vec<&'a str>)> {
    let mut model = None;
    let mut url = notes::DEFAULT_OLLAMA_URL.to_owned();
    let mut left = Vec::new();
    let mut rest = args.iter();
    while let Some(&arg) = rest.next() {
        match arg {
            "--model" => model = Some((*rest.next().ok_or("--model needs a name")?).to_owned()),
            "--url" => (*rest.next().ok_or("--url needs an address")?).clone_into(&mut url),
            other => left.push(other),
        }
    }
    let provider = match name {
        "ollama" => Provider::Ollama {
            url,
            model: model.ok_or("ollama needs --model; `ollama list` shows yours")?,
        },
        "claude" => Provider::Claude { model },
        "codex" => Provider::Codex { model },
        "gemini" => Provider::Gemini { model },
        other => {
            return Err(
                format!("unknown provider {other}: use ollama, claude, codex or gemini").into(),
            );
        }
    };
    Ok((provider, left))
}

/// Rewrites stdin as the instruction asks, as command mode does.
fn rewrite(provider_name: &str, args: &[&str]) -> Result {
    let (provider, instruction) = provider(provider_name, args)?;
    if instruction.is_empty() {
        return Err("rewrite needs an instruction, such as \"make it shorter\"".into());
    }
    let mut selection = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut selection)?;
    if selection.trim().is_empty() {
        return Err("rewrite reads the text to rewrite from stdin, and it was empty".into());
    }
    let started = Instant::now();
    eprintln!("Rewriting with {}…", provider.kind().name());
    let rewritten = monday_core::rewrite::rewrite(
        &provider,
        &selection,
        &instruction.join(" "),
        &AtomicBool::new(false),
    )?;
    eprintln!(
        "Written by {} in {:.1} s",
        rewritten.author,
        started.elapsed().as_secs_f64()
    );
    print!("{}", rewritten.text);
    Ok(())
}

/// Writes a meeting's notes with the provider named, then prints them.
fn write_notes(
    data_dir: &DataDir,
    meeting: MeetingId,
    provider_name: &str,
    args: &[&str],
) -> Result {
    let (provider, rest) = provider(provider_name, args)?;
    let mut prompt = None;
    let mut rest = rest.into_iter();
    while let Some(arg) = rest.next() {
        match arg {
            "--prompt" => {
                let file = rest.next().ok_or("--prompt needs a file")?;
                prompt = Some(
                    std::fs::read_to_string(file)
                        .map_err(|error| format!("could not read {file}: {error}"))?,
                );
            }
            other => return Err(format!("unknown option {other}").into()),
        }
    }

    let (template, prompt) = if let Some(prompt) = prompt {
        (None, prompt)
    } else {
        let template = TemplateId::default();
        (Some(template), notes::load_prompt(data_dir, template)?)
    };
    let store = Store::open(data_dir)?;
    let started = Instant::now();
    eprintln!("Writing notes with {}…", provider.kind().name());
    notes::write(
        &store,
        meeting,
        &provider,
        template,
        &prompt,
        &AtomicBool::new(false),
    )?;
    let written = store.notes(meeting)?.ok_or("the notes were not stored")?;
    eprintln!(
        "Written by {} in {:.1} s",
        written.author,
        started.elapsed().as_secs_f64()
    );
    for kind in NoteKind::ALL {
        let mut items = written.of_kind(kind).peekable();
        if items.peek().is_none() {
            continue;
        }
        println!("{}", kind.heading());
        for note in items {
            let sources: Vec<String> = note.sources.iter().map(ToString::to_string).collect();
            println!("- {}  [{}]", note.text, sources.join(", "));
        }
    }
    Ok(())
}

fn finalise(
    data_dir: &DataDir,
    speech: SpeechModel,
    compute: Compute,
    meeting: MeetingId,
) -> Result {
    let (engine, events) = Engine::start(engine_config(data_dir, speech, compute))?;
    engine.send(Command::ProcessMeeting(meeting))?;
    wait_ready(&events, meeting)?;
    print_meeting(engine.store(), meeting)?;
    engine.shutdown().map_err(|_| "engine thread panicked")?;
    Ok(())
}

fn redo_meeting(
    data_dir: &DataDir,
    speech: SpeechModel,
    compute: Compute,
    meeting: MeetingId,
    command: &str,
    range: &[&str],
) -> Result {
    let (redo, doing) = if command == "retranscribe" {
        (Redo::Transcript, "Transcribing")
    } else {
        (Redo::Speakers, "Detecting speakers")
    };
    let part = match range {
        [] => None,
        [from, to] => Some(Span::between(parse_seconds(from)?, parse_seconds(to)?)),
        _ => return Err("give both FROM and TO, or neither".into()),
    };
    let (engine, events) = Engine::start(engine_config(data_dir, speech, compute))?;
    engine.send(Command::Redo {
        meeting,
        redo,
        part,
    })?;
    let started = Instant::now();
    let mut done = false;
    for event in &events {
        match event {
            Event::Redoing { progress, .. } => {
                eprint!("\r{doing} {:>3.0}%", progress * 100.0);
                let _ = io::stderr().flush();
            }
            Event::Redone { meeting: m, .. } if m == meeting => {
                eprintln!("\r{doing} 100% in {:.1} s", started.elapsed().as_secs_f64());
                done = true;
                break;
            }
            Event::RedoFailed { error, .. } => return Err(error.into()),
            Event::Error(error) => return Err(error.into()),
            _ => {}
        }
    }
    if !done {
        return Err("the engine stopped".into());
    }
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
    for found in store.find(&Query::parse(query), 50)? {
        let Some(meeting) = store.meeting(found.meeting)? else {
            continue;
        };
        println!(
            "meeting {:>4}  {}  {}",
            meeting.id,
            format_local(meeting.started_at),
            meeting.title.unwrap_or_default()
        );
        for hit in found.hits {
            let place = match hit.place {
                Place::Line { start, .. } => clock(start),
                Place::Note(_) => "note".into(),
                Place::MyNotes => "my notes".into(),
            };
            println!("  [{place}] {}", hit.snippet);
        }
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
    let devices = cpal::devices()?;
    for device in devices.inputs {
        println!("input: {device}");
    }
    for device in devices.outputs {
        println!("output (loopback): {device}");
    }
    Ok(())
}

/// The model and task the cleanup flags pick.
fn cleanup_options(args: &mut Vec<String>) -> std::result::Result<(CleanupModel, Task), String> {
    let mut model = CleanupModel::default();
    // `notes` and `rewrite` have a `--model` of their own.
    if args.first().is_some_and(|command| command == "cleanup")
        && let Some(value) = take_value(args, "--model")
    {
        model = value.parse()?;
    }
    let mut style = Style::default();
    if let Some(value) = take_value(args, "--styling") {
        style.styling = value.parse()?;
    }
    if let Some(value) = take_value(args, "--structure") {
        style.structure = value.parse()?;
    }
    if let Some(value) = take_value(args, "--context") {
        style.context = value.parse()?;
    }
    let task = match take_value(args, "--instructions") {
        Some(instructions) => Task::Follow(instructions),
        None => Task::Tidy(style),
    };
    Ok((model, task))
}

/// Has a provider write `text`, as dictation modes do.
fn write(provider_name: &str, args: &[&str], task: &Task) -> Result {
    let mut args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
    let thinking = take_value(&mut args, "--thinking")
        .map(|level| level.parse())
        .transpose()?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (provider, text) = provider(provider_name, &args)?;
    let started = Instant::now();
    let written = monday_core::cleanup::provider::write(
        &provider,
        thinking,
        task,
        &text.join(" "),
        &AtomicBool::new(false),
    )?;
    eprintln!("written in {:.2?}", started.elapsed());
    println!("{written}");
    Ok(())
}

fn harnesses() {
    for harness in Harness::ALL {
        let status = harness::check(harness);
        println!("{}: {:?}", harness.kind().name(), status.readiness);
        for model in status.models {
            println!("  {:<28} {}", model.id, model.name);
        }
    }
}

/// Loads the model, then cleans `text` and says how long each step took.
fn cleanup(data_dir: &DataDir, text: &str, model: CleanupModel, task: &Task) -> Result {
    let models = LocalModels {
        dir: data_dir.models(),
    };
    if !models.missing(model.into()).is_empty() {
        let id = model.id();
        return Err(
            format!("{model} is missing; run `monday-cli models download {id}` first").into(),
        );
    }
    let started = Instant::now();
    let mut cleaner = models.cleaner(model)?;
    eprintln!("loaded in {:.2?}", started.elapsed());
    let started = Instant::now();
    cleaner.prepare(task)?;
    eprintln!("ready in {:.2?}", started.elapsed());
    let started = Instant::now();
    let tidied = cleaner.clean(text, task, &mut || false)?;
    eprintln!("cleaned in {:.2?}", started.elapsed());
    println!("{tidied}");
    Ok(())
}
