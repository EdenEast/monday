# Monday — Architecture

Status: draft. Decisions D1–D16 come from the first design session. Items under **Open questions** are not settled.

## Goal

A privacy-first, open source meeting recorder and note taker. It runs fully on device.

- Records your microphone and your computer's audio.
- Transcribes live with a local model (Parakeet).
- After the meeting, separates the remote speakers and lets you label them, so the transcript shows who said what.
- Later: writes meeting notes from the labelled transcript.

It is an open source alternative to Granola.

## Overview

```
                ┌──────────────────────── desktop app (one process) ───────────────────────┐
                │                                                                          │
                │  tray icon ─┐                                                            │
                │  hotkeys ───┼──► commands ──► monday-core Engine ──► events ──► GPUI window │
                │  GPUI ──────┘                      │                              (opt.)  │
                └────────────────────────────────────┼─────────────────────────────────────┘
                                                     │
  mic ─────► capture ─► resample 16k ─► VAD/chunk ─► transcribe ─┐
                 │                                               ├─► SQLite (segments)
  system ──► capture ─► resample 16k ─► VAD/chunk ─► transcribe ─┘
                 │
                 └──► Opus writer (one file per track)

  after stop:  system track ─► diarize (Sortformer) ─► attach speakers to segments ─► Ready
```

## Decisions

### D1. Platforms: Windows first, cross-platform by design

- Windows is the first implemented platform.
- Linux is second. macOS is welcome but not prioritised.
- An Android client is planned for later. It is an on-device recorder (mainly mic, for in-person meetings) running the same Rust core. Android blocks capturing most call apps' audio, so it is not a call recorder.
- Every OS-specific piece (audio capture, tray, hotkeys) sits behind a trait or in the desktop crate, so other platforms add an implementation rather than change callers.
- Consequence of Android: the core crate must not depend on GPUI or on desktop-only crates. GPUI does not target Android.

### D2. Capture: two separate streams

- The microphone and the system output (loopback) are captured as two separate tracks and kept separate end to end.
- The mic track is labelled "Me" without any model. Diarization only has to split the system track into remote speakers.

### D3. Product shape: tray app with an optional window, one process

- The app lives in the system tray by default.
- The full GPUI window can be opened from the tray and closed again without stopping a recording.
- Global hotkeys control recording.
- **One process.** The engine runs on its own threads. Tray, hotkeys and GPUI windows share the main event loop. This matches Meetily's shape and needs no IPC.
- **Proven by spike S1** (Windows, automated checks plus a manual run). GPUI's Windows message loop also pumps the hidden windows that `tray-icon` and `global-hotkey` create.
- Event flow: tray, hotkey and engine events all go into one `futures` unbounded channel. One GPUI foreground task awaits it and handles each event with `cx.update`. The engine thread sends with a plain non-blocking call, so it stays async-free (D12).
- Rules for the desktop crate, learned in S1:
  - Use `QuitMode::Explicit`. GPUI's default quits when the last window closes.
  - Tray and hotkey callbacks only send to the channel. They must never touch `App`, because they can fire inside the tray menu's modal loop.
  - Hook `cx.on_app_quit` to stop the engine, because GPUI can quit on its own, for example at logoff.
  - Add a single-instance guard. A second copy cannot register the hotkeys.
  - Re-copy Zed's `[patch.crates-io]` entries (for example `async-task`) on every GPUI revision bump.
  - Still to check: starting hidden at login, and the no-console `windows_subsystem = "windows"` build.

### D4. Summaries: planned, not built in v1

- A post-processing stage takes the final labelled transcript.
- The summary provider is pluggable: a local model, or a remote API (Anthropic or OpenAI) using the user's own key.
- Remote providers are opt-in, because they send transcript text off the device.

### D5. Transcription passes: live pass is final (provisional)

- VAD cuts each stream into speech chunks on pauses. Each chunk is transcribed live. That text is the transcript.
- Raw audio is always saved (D10), so a "re-transcribe with a bigger model" pass can be added later without redesign.
- Diarization runs after the meeting and attaches speakers to existing segments.
- **May change** after real use. The alternative is a fast live draft plus an automatic higher-quality final pass.

### D6. UI: GPUI on desktop, Compose on Android

- The desktop UI is GPUI, pinned to a specific git revision because its API changes often.
- The future Android UI is Kotlin with Jetpack Compose, calling the Rust core through UniFFI-generated bindings. Android needs Kotlin anyway for its foreground service, recording notification and permissions.
- Rule: the core crate never depends on a UI library. Each UI is a thin shell over the core's command and event API.

### D7. Speakers are labelled per meeting; no voice profiles

- Diarization yields "Speaker 1, 2, …" for each meeting, and the user names them after the meeting.
- No voice fingerprints are stored between meetings. Voice prints are biometric data.
- May be revisited later as an opt-in feature. Nothing in v1 depends on it.

### D8. Inference: `parakeet-rs` on `ort`

- Speech-to-text: Parakeet TDT 0.6B v3 int8 ONNX (base or the "Ultra" fine-tune) through `parakeet-rs`, which runs on ONNX Runtime via `ort`.
- Diarization: Sortformer through `parakeet-rs` (`sortformer` feature), on the system track only.
- VAD: Silero on the same `ort`, unless a simple energy VAD proves enough (Murmure uses one).
- Each stage sits behind a small trait (`Transcriber`, `Diarizer`, `Vad`). Fallbacks: raw `ort` with our own decoder, or sherpa-onnx, if the crate stalls or blocks Android.
- CPU first. GPU providers (DirectML on Windows) are an optional later feature.
- **Proven by spike S3** (`parakeet-rs` 0.4.4, Ryzen 9 7900, synthetic LibriSpeech data):
  - Chunked transcription runs at 3–4% of real time per track with 4 threads, and two tracks still run far faster than real time. Text appears about 1 s after speech ends.
  - Word error rate when chunked: 2.6% (base), 2.3% (Ultra). Silero VAD beats a simple energy VAD (3.9%).
  - Sortformer: 5–7% diarization error on 15- and 60-minute calls, with the right speaker count. Word timestamps (80 ms grid) gave every system word the right speaker.
- **Model: Ultra int8.** Same speed and size as base, slightly more accurate, and robust on long inputs.
- Rules for the `asr` and `diarize` modules, learned in S3:
  - **Always chunk.** Whole-file transcription fails above about 4.4 minutes, and the base model silently drops sentences on long inputs. Maximum chunk length is still to tune (20 s can split sentences; 30–60 s adds latency).
  - Use one transcriber thread with one shared model, fed chunks from both tracks in order. This halves RAM (about 940 MB peak).
  - Use Sortformer's streaming `feed()`/`flush()` API for long meetings. One-shot diarization used about 2 GB at 60 minutes. Labels must stay stable across calls (untested).
  - Capture needs a streaming resampler to 16 kHz mono.
  - Join punctuation tokens to the previous word.
  - Ship `DirectML.dll` next to the exe and bundle the VC++ runtime. `ort` loads DirectML even on CPU.
  - Pin `parakeet-rs` and `ort` exactly.
- Still open: accuracy on real calls (expect speaker merge/split fixes in the labelling UI), slower laptop CPUs, and a licence review of Sortformer's OpenMDW-1.1.

### D9. Models download on first run

- The installer is small. First launch downloads the chosen model and verifies its checksum.
- This is the only network call made by default, and it sends no user data.
- Models are pinned by URL + SHA-256 in a manifest compiled into the app.
- Downloads: about 670 MB for Parakeet Ultra int8, 402 MB for Sortformer, and 2.3 MB for Silero VAD. S3's `manifest.csv` on the `spikes` branch has the URLs and hashes.
- The only int8 Ultra build is a small third-party upload. We should quantise and host our own copy before release.
- Credit the CC-BY-4.0 models in the app.

### D10. Audio is kept, compressed, and deletable

- The mic and system tracks are stored as separate Opus files (roughly 15 MB per hour per track).
- Keeping audio enables playback, re-transcription and re-diarization.
- Each meeting can be deleted. An optional setting auto-deletes audio after N days and keeps the text.

### D11. Storage: SQLite + audio folder

- One SQLite database holds meetings, transcript segments and speakers, with full-text search (FTS5) over transcripts.
- Audio files live in a folder next to it, one folder per meeting.
- SQLite works on Android too, so the schema is shared.

### D12. Concurrency: dedicated threads and bounded channels

- The core uses plain `std` threads per pipeline stage, connected by bounded channels.
- No async runtime in the core. Inference and audio gain nothing from async, GPUI has its own executor, and plain threads bind easily to Android.
- The audio callback only copies samples into a channel. It never blocks, allocates heavily or locks.
- If transcription falls behind, chunks queue up; audio is never dropped, because the Opus writer is fed before the transcriber.

### D13. Recording starts manually

- A recording starts only from a hotkey or a tray click. There is no meeting detection and no auto-record.
- The tray icon changes while recording. An optional sound plays on start and stop.

### D14. Crash safety: audio and transcript survive

- Audio is written to disk in small chunks as it arrives.
- Each transcript segment is committed to SQLite when produced.
- On startup, a meeting left in `Recording` state is marked `Interrupted` and can be finalised (diarized) normally.

### D15. Capture uses `cpal`, after a spike

- `cpal` captures the mic, and captures system audio through WASAPI loopback by opening the output device as an input.
- The same crate covers Linux and Android later.
- **Proven by spike S2** (`cpal` 0.18.2, Windows). Opening the output device with `build_input_stream` turns on loopback. Mic and loopback run together with no dropped buffers, at under 1% of one core.
- Rules for the `capture` module, learned in S2:
  - **Fill loopback silence.** Loopback sends no packets while nothing plays (gaps of 3 s or more). The writer adds silence wherever timestamps jump by more than 5 ms. For live transcription, the capture thread must also add silence on a timer, not only when the next packet arrives.
  - Use cpal's callback timestamps on the shared clock. Loopback timestamps mark when sound reaches the device.
  - Rebuild the stream when the default device changes. cpal reports the old stream as invalid (twice per switch) and does not follow the new default. Debounce the event.
  - Resample. Devices vary (48 kHz stereo float here, 44.1 kHz mono on others).
  - System audio follows the Windows volume slider, so normalise it before transcription.
  - Loopback records everything, including Monday's own start and stop sounds.
  - Flush WAV/Opus headers early and every second, so a killed recorder keeps its audio.
- Still open: drift over 30 minutes or more (short runs suggest under about 35 ppm), unplugging a device mid-recording, and the mic-vs-system offset when using speakers.
- Fallback if needed later: the `wasapi` crate, which also allows per-process capture.

### D16. Speaker bleed: dedupe in v1, echo cancellation later

- With speakers instead of headphones, the mic also hears remote voices, so their words could appear twice and be labelled "Me".
- v1 drops a mic segment when it overlaps a system segment in time and its text closely matches. This is pure Rust and unit-testable.
- If dedupe is not enough in real use, add WebRTC echo cancellation on the mic, using the system track as the reference signal.

## Crate layout

```
crates/
  core/      monday-core     Engine, pipeline, capture, inference, storage. No UI deps.
  desktop/   monday-desktop  Binary. GPUI window, tray, global hotkeys. Depends on core.
  cli/       monday-cli      Dev tool: transcribe or diarize a WAV file, run the pipeline headless.
  (later) ffi/  monday-ffi   UniFFI bindings for Android.
```

- `core` is split into modules, not crates, until a second consumer needs a split: `capture`, `pipeline`, `asr`, `diarize`, `store`, `models`, `engine`.
- `cli` exists so models and the pipeline can be measured without the UI. It is the first consumer of `core`.

## Core API

The UI talks to the engine with commands and listens for events. Reads go straight to the store.

```rust
let (engine, events) = Engine::start(config)?;   // events: Receiver<Event>

engine.send(Command::StartRecording)?;
engine.send(Command::StopRecording)?;
engine.send(Command::RenameSpeaker { meeting, speaker, name })?;
engine.send(Command::DeleteMeeting(meeting))?;

enum Event {
    RecordingStarted { meeting: MeetingId },
    Segment(Segment),                       // live transcript line
    RecordingStopped { meeting: MeetingId },
    Processing { meeting: MeetingId, progress: f32 },
    MeetingReady { meeting: MeetingId },
    ModelDownload { progress: f32 },
    Error(EngineError),
}

engine.store().meetings()?;                 // read-only queries
engine.store().transcript(meeting)?;
```

This shape maps directly to UniFFI later: commands become methods, events become a callback interface.

## Data model

```
Meeting   id, title, started_at, ended_at, state
Track     meeting_id, source (Mic | System), audio_path, sample_rate
Segment   id, meeting_id, source, start_ms, end_ms, text, speaker_id?
Speaker   id, meeting_id, ordinal, name?          -- system-track speakers only
```

- Mic segments have `source = Mic` and are shown as "Me". They never get a `speaker_id`.
- All times are milliseconds from meeting start, on one shared clock (see Timeline).

### Meeting lifecycle

```
Recording ──stop──► Processing ──diarized──► Ready
    │                    │
  crash               failure ──► Failed (retry allowed)
    ▼
Interrupted ──finalise──► Processing
```

## Pipeline details

### Timeline

- Both streams are stamped against one monotonic clock taken at recording start.
- Each captured buffer records its start time on that clock, so mic and system segments interleave correctly even if the devices drift.

### Live transcription

1. Capture delivers device-rate samples per track.
2. Samples go to the Opus writer at device quality, and to a 16 kHz mono resampler.
3. The VAD cuts speech chunks on pauses, with a maximum chunk length so long monologues still appear live.
4. The transcriber turns each chunk into a `Segment`, which is stored and emitted as an event.

### After the meeting

1. Sortformer runs over the whole system track and produces speaker turns.
2. Each system segment gets the speaker with the most time overlap. Segments that span a speaker change are split at word timestamps where available.
3. The meeting becomes `Ready`. The UI asks the user to name Speaker 1, 2, ….

## Delivery order

Spikes first, because each one can invalidate a decision.

1. **S1 — event loop.** GPUI window + `tray-icon` + `global-hotkey` in one Windows process. Proves D3. **Done: works, with caveats (see D3).**
2. **S2 — capture.** `cpal` mic + loopback to two WAV files for 30 minutes. Check sync, drift and loopback quality. Proves D15. **Done: works, with caveats (see D15). Long drift run still pending.**
3. **S3 — models.** `monday-cli` transcribes a WAV with `parakeet-rs`, and runs Sortformer on a recorded call. Measure speed on CPU (real-time factor) and diarization quality. Proves D8. **Done: works, with caveats (see D8). Real-call test still pending.**
4. **Headless pipeline.** `monday-cli record`: two tracks → live segments → SQLite → diarize. Crash recovery (D14) included.
5. **Desktop shell.** Tray, hotkeys, model download, a window showing the live transcript.
6. **Labelling.** Post-meeting view to name speakers, play audio by segment, search and delete.
7. **Later.** Summaries (D4), Linux, re-transcribe action, Android via `monday-ffi`.

## Risks

- **Speaker bleed.** Text dedupe (D16) may miss partial overlaps. Watch for it in S2/S3 recordings made on laptop speakers.
- **GPUI churn.** No stable releases; pin a revision and upgrade deliberately.
- **`ort` is a release candidate** (2.0.0-rc). Pin exact versions.
- **Sortformer limits.** Up to 8 speakers; accuracy on real calls is unproven until S3.
- **Long meetings on slow CPUs.** If transcription falls behind real time, live text lags. Queueing keeps it correct; S3 measures the margin.

## Prior art

- **Meetily** (Tauri + Next.js): one process. The UI calls the Rust engine through Tauri commands and events. Tray via Tauri's tray feature, no global hotkeys found. Mixes mic and system audio into one stream. Uses `whisper-rs` and Parakeet via `ort`, SQLite via `sqlx`, and Ollama or cloud APIs for summaries.
- **Murmure** (Tauri dictation app, AGPL-3.0 — learn from it, never copy code into this MIT project): one process with Tauri's tray. Runs Parakeet TDT 0.6B v3 int8 ONNX (the "Parakeet Ultra" fine-tune) by calling `ort` directly, with a hand-written TDT decoder. CPU only. Splits audio on pauses with a simple energy VAD, pads each chunk with 0.25 s of silence, and transcribes chunks independently. No diarization.

## Open questions

- Q17. Linux tray and hotkeys under Wayland (deferred until Linux work starts).
- Q18. Summary provider design (deferred until D4 is built).
