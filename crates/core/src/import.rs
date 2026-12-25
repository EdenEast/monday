//! Importing an audio file as a meeting (#16), for recordings made
//! elsewhere, such as on a phone or a voice recorder.
//!
//! ```text
//! import thread: file ─► decode ─► mono 48 kHz ─► Opus file (import-….opus.part)
//!                                       └─► SpeechPath ─► transcribe ─► lines in memory
//!                then: meeting + track + lines in one transaction (Processing)
//! processor:     diarize ─► Ready, like a stopped recording
//! ```
//!
//! The file becomes the meeting's one track, a mono mix of all its
//! channels. It is stored as the system track, the one diarization splits
//! into speakers, so there is no "Me": every speaker comes from
//! diarization. The VAD and transcriber are a recording's own
//! ([`SpeechPath`]), so an import reads like a recorded meeting.
//!
//! Nothing reaches the store until the whole file is transcribed. So
//! cancelling, a failure or a crash before then leaves no meeting, only the
//! scratch track, which is removed here or at a later start.
//!
//! Diarization goes through the processor queue, so only one diarizer runs
//! at a time. A [`Control`] follows the import there: cancelling stops
//! diarization too, and deletes the new meeting.
//!
//! An import has no wall clock of its own. It is placed so that it ends
//! when the file was last modified, which is usually when the recorder
//! stopped.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant, SystemTime};

use crate::BoxError;
use crate::audio::decode;
use crate::audio::opus_file::{self, OpusWriter};
use crate::audio::resample::{Resampler, downmix};
use crate::audio::timeline::frames_to_duration;
use crate::data_dir::DataDir;
use crate::engine::{Config, Event};
use crate::meeting::{MeetingId, MeetingState, Source};
use crate::models::SpeechModel;
use crate::pipeline::{self, PROGRESS_EVERY, ProcessError, SpeechPath};
use crate::store::{Import, NewSegment, Store};

/// A scratch track this old belongs to no running import: an active one
/// is written to every few seconds.
const STALE: Duration = Duration::from_mins(10);

/// The meeting an import became. It is `Processing`: diarization is next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Imported {
    pub meeting: MeetingId,
    pub ended_at: SystemTime,
}

/// One import's switches, shared by the engine, the import thread and the
/// processor.
#[derive(Debug)]
pub(crate) struct Control {
    /// Stops the work: set by a cancel, or by the engine shutting down.
    stop: AtomicBool,
    /// Set before `stop` when the user cancels, so the import removes what
    /// it made even if the engine then shuts down. A shutdown alone leaves
    /// the meeting `Processing`, to be processed on the next start.
    by_user: AtomicBool,
    /// Cleared just before the import's last events are sent, so another
    /// import can start as soon as the UI hears this one ended.
    busy: AtomicBool,
}

impl Control {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            stop: AtomicBool::new(false),
            by_user: AtomicBool::new(false),
            busy: AtomicBool::new(true),
        })
    }

    pub(crate) fn cancel(&self) {
        self.by_user.store(true, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
    }

    pub(crate) fn shut_down(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// The flag the work checks.
    pub(crate) fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    /// Ends the import and sends its last events.
    pub(crate) fn end(&self, events: &SyncSender<Event>, last: impl IntoIterator<Item = Event>) {
        self.busy.store(false, Ordering::SeqCst);
        for event in last {
            let _ = events.send(event);
        }
    }
}

/// The import thread. Transcribes `file` into a `Processing` meeting, then
/// hands it to `diarize`, which queues it for the processor and says
/// whether it could. If the import ends here instead, failed or cancelled,
/// it says so with its last events.
pub(crate) fn run(
    config: &Config,
    file: &Path,
    events: &SyncSender<Event>,
    control: &Control,
    diarize: impl FnOnce(Imported) -> bool,
) {
    let failed = |error: String| {
        log::error!("importing {} failed: {error}", file.display());
        control.end(events, [Event::ImportFailed { error }]);
    };
    let importing = |progress| Event::Importing {
        file: file.to_owned(),
        progress,
    };
    let _ = events.send(importing(0.0));
    let store = match Store::open(&config.data_dir) {
        Ok(store) => store,
        Err(error) => return failed(error.to_string()),
    };
    let mut last = Instant::now();
    let imported = import(config, &store, file, control.stop_flag(), &mut |progress| {
        if last.elapsed() >= PROGRESS_EVERY {
            last = Instant::now();
            let _ = events.send(importing(progress));
        }
    });
    match imported {
        Ok(imported) => {
            log::info!(
                "imported {} as meeting {}",
                file.display(),
                imported.meeting
            );
            let _ = events.send(Event::Imported {
                meeting: imported.meeting,
            });
            if !diarize(imported) {
                failed("the processor has stopped".into());
            }
        }
        Err(ProcessError::Cancelled) => finished(&store, None, None, control, events),
        Err(ProcessError::Failed(error)) => failed(error),
    }
}

/// Ends an import whose meeting the processor has diarized, or did not
/// diarize because it was stopped (`outcome` is `None`). Also ends an
/// import stopped before it had a meeting (`meeting` is `None`).
///
/// A user's cancel removes the meeting. A shutdown keeps it `Processing`,
/// so it is processed on the next start, and says nothing: no one listens.
pub(crate) fn finished(
    store: &Store,
    meeting: Option<MeetingId>,
    outcome: Option<Event>,
    control: &Control,
    events: &SyncSender<Event>,
) {
    if let Some(outcome) = outcome {
        return control.end(events, [outcome]);
    }
    if !control.by_user.load(Ordering::SeqCst) {
        return control.end(events, []);
    }
    let Some(meeting) = meeting else {
        return control.end(events, [Event::ImportCancelled]);
    };
    match store.delete_meeting(meeting) {
        Ok(()) => control.end(
            events,
            [Event::MeetingDeleted { meeting }, Event::ImportCancelled],
        ),
        Err(error) => {
            // Keep it out of the processing queue on the next start.
            let error =
                format!("the import was cancelled, but its meeting could not be removed: {error}");
            log::error!("{error}");
            let ended_at = SystemTime::now();
            let failed = MeetingState::Failed {
                ended_at,
                error: error.clone(),
            };
            let _ = store.set_state(meeting, &failed);
            control.end(
                events,
                [
                    Event::MeetingFailed {
                        meeting,
                        error: error.clone(),
                    },
                    Event::ImportFailed { error },
                ],
            );
        }
    }
}

/// Decodes `file`, saves it as a track and transcribes it, then adds it to
/// the store as a `Processing` meeting. `progress` runs from 0 to 1 as the
/// file is read. Stops with [`ProcessError::Cancelled`] once `stop` is set.
pub fn import(
    config: &Config,
    store: &Store,
    file: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Imported, ProcessError> {
    let scratch = scratch_path(&config.data_dir);
    let result = transcribe_file(config, &scratch, file, stop, progress).and_then(|track| {
        if stop.load(Ordering::Relaxed) {
            return Err(ProcessError::Cancelled);
        }
        land(store, file, &scratch, &track, config.speech)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&scratch);
    }
    result
}

/// Removes scratch tracks no running import is writing: left by a crash,
/// or by an engine that quit mid-import.
pub(crate) fn remove_stale_scratch(data_dir: &DataDir) {
    let Ok(entries) = std::fs::read_dir(data_dir.audio()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age >= STALE));
        if name.starts_with("import-") && name.ends_with(".opus.part") && stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A scratch track no other import uses, also across processes, inside
/// the audio folder so moving it into a meeting is a rename.
fn scratch_path(data_dir: &DataDir) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    data_dir
        .audio()
        .join(format!("import-{}-{nanos}.opus.part", std::process::id()))
}

/// A decoded and transcribed file, before it is a meeting.
struct Track {
    length: Duration,
    segments: Vec<NewSegment>,
}

fn transcribe_file(
    config: &Config,
    scratch: &Path,
    file: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Track, ProcessError> {
    let mut speech = SpeechPath::new(config.models.vad(Source::System)?);
    let mut transcriber = config.models.transcriber(config.speech)?;
    let mut segments = Vec::new();
    let mut transcribe = |chunks: Vec<_>| -> Result<(), BoxError> {
        for chunk in chunks {
            let transcript = transcriber.transcribe(&chunk)?;
            segments.extend(pipeline::segment(&chunk, transcript));
        }
        Ok(())
    };
    if let Some(folder) = scratch.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut writer = OpusWriter::create(scratch, 1)?;
    // From the file's rate to 48 kHz, rebuilt if the rate changes.
    let mut to_track: Option<(u32, Resampler)> = None;
    let (mut mono, mut track) = (Vec::new(), Vec::new());
    let decoded = decode::decode(file, &mut |block| {
        if stop.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        // Every channel counts: speech may be in any of them.
        mono.clear();
        downmix(block.samples, usize::from(block.channels.get()), &mut mono);
        let rate = block.rate.get();
        let samples = if rate == opus_file::RATE {
            &mono
        } else {
            if to_track.as_ref().is_none_or(|(r, _)| *r != rate) {
                to_track = Some((rate, Resampler::new(rate, opus_file::RATE)));
            }
            track.clear();
            if let Some((_, resampler)) = &mut to_track {
                resampler.process(&mono, &mut track);
            }
            &track
        };
        writer.write(samples)?;
        transcribe(speech.feed(samples, 1)?)?;
        progress(block.progress);
        Ok(())
    });
    match decoded {
        Err(_) if stop.load(Ordering::Relaxed) => return Err(ProcessError::Cancelled),
        Err(error) => return Err(error.into()),
        Ok(()) => {}
    }
    if let Some((_, resampler)) = &mut to_track {
        track.clear();
        resampler.flush(&mut track);
        writer.write(&track)?;
        transcribe(speech.feed(&track, 1)?)?;
    }
    transcribe(speech.finish()?)?;
    let frames = writer.finish()?;
    if frames == 0 {
        return Err(ProcessError::Failed("the file has no audio".into()));
    }
    Ok(Track {
        length: frames_to_duration(frames, opus_file::RATE),
        segments,
    })
}

fn land(
    store: &Store,
    file: &Path,
    scratch: &Path,
    track: &Track,
    speech: SpeechModel,
) -> Result<Imported, ProcessError> {
    let ended_at = std::fs::metadata(file)
        .and_then(|meta| meta.modified())
        .unwrap_or_else(|_| SystemTime::now());
    let started_at = ended_at.checked_sub(track.length).unwrap_or(ended_at);
    let title = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned());
    let meeting = store.add_import(&Import {
        title: title.as_deref().filter(|t| !t.trim().is_empty()),
        started_at,
        ended_at,
        audio: scratch,
        segments: &track.segments,
        speech,
    })?;
    Ok(Imported { meeting, ended_at })
}
