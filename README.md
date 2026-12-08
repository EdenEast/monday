# Monday

A privacy-first meeting recorder and transcriber that runs fully on your device.

It records your microphone and your computer's audio as two tracks. It transcribes them live with a local model, then separates the remote speakers so the transcript shows who said what. It can also import a recording made elsewhere, such as on a phone, and write meeting notes: a summary, decisions and action items. Notes come from a local model through Ollama, or from your own Claude or Codex subscription when you ask. Nothing leaves the machine by default; the only network call is the one-time model download.

Status: recording, live transcription and speaker separation work end to end on Windows, from the tray app or `monday-cli`. Linux (Wayland with PipeWire) records and transcribes both tracks, including speaker separation. Synthetic speech has been tested through a virtual microphone and system loopback on an AVX2 CPU under KDE Plasma; physical microphone speech was subsequently confirmed by the user. niri/DankMaterialShell remain untested. Android is in progress: the app builds as a debug APK and records, transcribes and processes on an x86_64 emulator. It has not yet run on a phone.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and its decisions.

## Crate layout

```
crates/
  core/      monday-core     Engine, capture, VAD, ASR, diarization, storage. No UI or async runtime.
  native/    monday-native   Tray app: tray icon, global hotkey, on-demand GPUI windows.
  cli/       monday-cli      Headless dev tool: record, import, transcribe, notes, models, meetings.
  monday/    monday          The Tauri desktop app. Not a workspace member; see its README.
```

- UIs talk to `monday-core` through one API: `Engine::start`, `Engine::send(Command)`, a channel of `Event`s, and `Engine::store()` for reads.
- Capture uses `cpal`: the mic, plus system audio through WASAPI loopback on Windows and PipeWire on Linux. Speech models run on ONNX Runtime through `parakeet-rs`: Silero VAD, Parakeet TDT 0.6B v3 (Ultra, int8), and Sortformer for diarization.

## Build

You need:

- Rust. The version is pinned in `rust-toolchain.toml`; `rustup` installs it.
- On Windows, the MSVC build tools.
- CMake, to build libopus (the Opus encoder).
- On Linux, the libraries in `flake.nix`: PipeWire, ALSA, OpenSSL, fontconfig, freetype, Wayland, xkbcommon and Vulkan, plus clang for PipeWire's bindings. Monday's Tauri app (`crates/monday`) also needs WebKitGTK 4.1, GTK 3 and libsoup 3, which are in the flake, and Node.js, which is not.

On Linux with Nix, the flake gives a shell with the libraries, CMake and `rustup`. With direnv, allow it once and it loads whenever you enter the folder:

```sh
direnv allow        # or: nix develop
```

```sh
cargo build --workspace
```

The first build fetches GPUI from Zed's git repository and a prebuilt ONNX Runtime from `cdn.pyke.io`, so it takes a few minutes.

## Data folder

Everything lives in one per-user folder: `%LOCALAPPDATA%\Monday` on Windows, and `~/.local/share/Monday` (the XDG data folder) on Linux.

- `monday.db`: meetings, transcripts and speakers (SQLite).
- `models/`: the downloaded models, about 1.1 GB.
- `audio/<meeting>/mic.opus` and `system.opus`: the recorded tracks.
- `logs/monday.log`: rotating log files written by the Tauri app, including panics and startup errors.

`monday-cli` takes `--data-dir DIR` or `MONDAY_DATA_DIR` to use another folder.

## Run

Download the models once (about 1.1 GB, checked against pinned SHA-256 hashes; an interrupted download resumes):

```sh
cargo run --release -p monday-cli -- models download
```

Record from the default mic and speakers. Live lines print as they are transcribed; press Enter to stop, and the labelled transcript follows:

```sh
cargo run --release -p monday-cli -- record
```

Other commands:

```sh
monday-cli record --seconds 60              # stop by itself
monday-cli record --replay mic.wav system.wav [--fast]   # replay files instead of capturing
monday-cli import memo.m4a                  # a recording as a meeting; Enter cancels
monday-cli transcribe call.wav --diarize    # one file, offline
monday-cli meetings                         # list meetings
monday-cli show 3                           # print a transcript
monday-cli export 3 [--text] [--out FILE]   # as Markdown or plain text, with speakers and times
monday-cli finalise 3                       # process an interrupted or failed meeting
monday-cli search budget                    # titles, transcripts and notes
monday-cli search '"next quarter" tag:acme speaker:ada from:2026-03'
monday-cli tag 3 Acme                       # tag a meeting; untag 3 Acme removes it
monday-cli tags                             # tags and how many meetings have each
monday-cli devices                          # list audio devices
monday-cli play clip.wav --device Steam     # play into a device, e.g. a silent loopback target
```

`MONDAY_LOG=info` (or `debug`) prints what the engine is doing, including live latency.

Desktop app. It starts in the tray with no window:

```sh
cargo run -p monday-native
```

- On first run it downloads the models (about 1.1 GB) and shows the progress in its window.
- Press `Ctrl+Alt+R` to start or stop a recording. You can change this shortcut in Settings. The tray dot turns red while recording and amber while processing.
- Press `Ctrl+Alt+P` to pause a recording for a private moment, and again to resume. Pause and Resume are also in the tray menu and the window. Nothing is recorded while paused, and the microphone is released. The tray icon shows two blue bars, and the transcript marks where the pause was.
- The window shows the live transcript. Closing it does not stop a recording.
- **Import file** in the window, or dropping a file onto the window, turns an audio file (WAV, MP3, M4A/AAC, FLAC, Ogg Vorbis or Opus) into a meeting. Every speaker comes from speaker separation; there is no "Me". The header shows the progress, and the same button cancels.
- The sidebar lists past meetings and searches every transcript.
- In a meeting, **Copy Markdown**, **Copy text** and **Save…** export the transcript with speaker names and times. A `.txt` file name saves plain text.
- In a meeting you can rename it and its speakers, merge two speakers, move a line to another speaker (click the speaker's name), play any line with ▶, finalise an interrupted meeting, and delete a meeting with its audio.
- Left-click the tray icon, or use its menu, to open the window.
- Open Settings from the tray menu or the window to choose the microphone, the output, and the recording and pause shortcuts. You can also choose a folder, such as an Obsidian vault, where each meeting is saved as Markdown once it is ready. Changes apply straight away; a device change applies from the next recording.
- Choose "Quit" from the tray menu to exit.
- Only one copy runs at a time. A second copy exits straight away. On Linux it first asks the running copy to open its window.

### The Tauri app

[crates/monday](crates/monday/README.md) is a desktop app with a transcript-first window that uses the same meetings, notes and settings. Run one desktop app at a time because they share one lock.

### Linux

Linux support targets Wayland with PipeWire. X11 is not supported.

- **Shortcuts.** On Wayland, configure a custom shortcut in your desktop environment that runs `monday-native toggle`, such as `Ctrl+Alt+R`, and another that runs `monday-native pause`, such as `Ctrl+Alt+P`. Monday must already be running. Use the full path to the binary if your desktop cannot find it; when testing a development build, run it with the project environment loaded.

- **Validation.** On wrath (AVX2, KDE Plasma Wayland), synthetic speech passed offline transcription, two-track replay, and live PipeWire capture through a virtual microphone and system loopback, including speaker separation. The desktop toggle started and stopped recording, and the tray icon was visible in Plasma. The user subsequently confirmed physical microphone speech works. niri/DankMaterialShell remain untested.

- **Tray.** The tray icon is a StatusNotifierItem over D-Bus. KDE, COSMIC, waybar and DankMaterialShell show it; GNOME needs the AppIndicator extension. Without a tray, run `monday-native` again to open the window.
- **System audio.** Monday records what plays on the chosen output through PipeWire. Microphone selection excludes output loopback devices, including when an input and output share a name. Under plain ALSA it can record the mic only.

### Android

Android is in progress. The Android app is the same Tauri app as the desktop one, recording the phone's microphone only. It is for in-person meetings, so every voice is split into speakers; none is "Me". The `android` dev shell has the SDK, NDK, emulator and `cargo-ndk`; the recipes enter it themselves.

```sh
just android-apk                   # debug APK for a phone (arm64-v8a), in target/android-apk/
just android-apk x86_64            # the same for the emulator
just android-install x86_64        # adb install it (the default is arm64-v8a)
just android-keystore              # create a local release keystore in ~/.config/monday/
just android-release               # release-signed APK for a phone (arm64-v8a)
just android-install-release       # adb install the release-signed APK
```

On first launch the app asks for the microphone and notifications, then downloads the models (about 1 GB). A notification shows while it records or processes, so Android keeps it running in the background. Import, **Save as…**, the export folder and the Claude and Codex notes providers are desktop-only for now.

`monday-cli` also runs on a device or emulator over `adb`:

```sh
just android-emulator              # headless x86_64 emulator; leave it running
just android-push                  # build monday-cli and copy it over (arm64-v8a for a phone)
just android-run models download
just android-run transcribe speech.wav --diarize   # after: adb push speech.wav /data/local/tmp/monday/
```

To use a phone plugged into another machine, run its adb server with `adb -a nodaemon server start` there, and point this machine at it with `export ADB_SERVER_SOCKET=tcp:<that machine>:5037`. Both must run the same adb version.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests that need real models, test audio or audio devices are ignored by default:

```sh
# Models and the S3 test data (spikes branch, spikes/s3-models/data):
MONDAY_TEST_MODELS=<data folder>/models \
MONDAY_TEST_PAIR=<s3 data>/pair \
MONDAY_TEST_CALLS=<s3 data> \
cargo test --release -p monday-core --test with_models -- --ignored --test-threads 1

# A microphone:
cargo test -p monday-core --test devices -- --ignored
```

On Windows, `crates/native/verify.ps1` drives the built desktop app with synthetic input and checks its log:

```powershell
cargo build -p monday-native
powershell -ExecutionPolicy Bypass -File crates\native\verify.ps1
```

It runs the app on a fresh data folder, with the models hard-linked from `-Models` (default: `%LOCALAPPDATA%\Monday\models`, which must be on the same drive as `%TEMP%`). It records a short meeting with the real models and briefly starts a first-run download. It presses real global hotkeys, so leave the machine alone while it runs (about a minute).

## Deployment

There is no installer yet. A Windows install must ship `DirectML.dll` next to the exe and the VC++ runtime; see "Deployment" in the architecture document.

## Licence

MIT. See [LICENSE](LICENSE).

The models are downloaded separately and keep their own licences:

- Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream: CC-BY-4.0.
- Streaming Sortformer v3 by NVIDIA: OpenMDW-1.1.
- Silero VAD: MIT.
