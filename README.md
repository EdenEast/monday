# Monday

A privacy-first meeting recorder and transcriber that runs fully on your device.

It records your microphone and your computer's audio as two tracks. It transcribes them live with a local model, then separates the remote speakers so the transcript shows who said what. It can also import a recording made elsewhere, such as on a phone, and write meeting notes: a summary, decisions and action items. Notes come from a local model through Ollama, or from your own Claude or Codex subscription when you ask. Nothing leaves the machine by default; the only network call is the one-time model download.

Status: recording, live transcription and speaker separation work end to end on Windows, from the tray app or `monday-cli`. Linux (Wayland with PipeWire) records and transcribes both tracks, including speaker separation. Synthetic speech has been tested through a virtual microphone and system loopback on an AVX2 CPU under KDE Plasma; physical microphone speech was subsequently confirmed by the user. niri/DankMaterialShell remain untested. Android is in progress: the app records, transcribes and processes on an x86_64 emulator and on a phone, including through a Bluetooth headset's mic.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and its decisions.

## Crate layout

```
crates/
  core/      monday-core     Engine, capture, VAD, ASR, diarization, storage. No UI or async runtime.
  cli/       monday-cli      Headless dev tool: record, import, transcribe, notes, models, meetings.
  monday/    monday          The Tauri desktop app. Not a workspace member; see its README.
```

- UIs talk to `monday-core` through one API: `Engine::start`, `Engine::send(Command)`, a channel of `Event`s, and `Engine::store()` for reads.
- Capture uses `cpal`: the mic, plus system audio through WASAPI loopback on Windows and PipeWire on Linux. Models run on ONNX Runtime through `parakeet-rs`: Silero VAD, a Parakeet TDT 0.6B int8 speech model (Ultra by default; v3, v2 and Orukeet are a download away), and Sortformer for diarization. On the desktop, Cohere Transcribe 2, Parakeet 110M, Moonshine and Whisper run on transcribe.cpp instead.

## Build

You need:

- Rust. The version is pinned in `rust-toolchain.toml`; `rustup` installs it.
- On Windows, the MSVC build tools.
- CMake, to build libopus (the Opus encoder) and, for dictation cleanup and the Cohere, Parakeet 110M, Moonshine and Whisper speech models, llama.cpp and transcribe.cpp. On Windows, keep the checkout's path under about 95 characters: llama.cpp's build files nest deep enough to pass the 260-character path limit beyond that (or set `CARGO_TARGET_DIR` to a short folder).
- On Linux, the libraries in `flake.nix`: PipeWire, ALSA and OpenSSL, plus clang for PipeWire's bindings. The Tauri app also needs WebKitGTK 4.1, GTK 3, libsoup 3 and libayatana-appindicator, which are in the flake, and Node.js, which is not.

On Linux with Nix, the flake gives a shell with the libraries, CMake and `rustup`. With direnv, allow it once and it loads whenever you enter the folder:

```sh
direnv allow        # or: nix develop
```

```sh
cargo build --workspace
```

This builds the core and CLI. To build the Tauri app, run `just build` or follow its [README](crates/monday/README.md). The first Rust build fetches a prebuilt ONNX Runtime from `cdn.pyke.io`, so it takes a few minutes.

## Data folder

Everything lives in one per-user folder: `%LOCALAPPDATA%\Monday` on Windows, and `~/.local/share/Monday` (the XDG data folder) on Linux.

- `monday.db`: meetings, transcripts and speakers (SQLite).
- `models/`: the downloaded models, about 1.1 GB, plus 0.1 to 1.7 GB for each extra speech model.
- `audio/<meeting>/mic.opus` and `system.opus`: the recorded tracks.
- `logs/monday.log`: rotating log files written by the Tauri app, including panics and startup errors.

`monday-cli` takes `--data-dir DIR` or `MONDAY_DATA_DIR` to use another folder.

## Run

Download the models once (about 1.1 GB, checked against pinned SHA-256 hashes; an interrupted download resumes):

```sh
cargo run --release -p monday-cli -- models download
```

Other speech models download the same way, and `--speech` picks one for any command:

```sh
cargo run --release -p monday-cli -- models status
cargo run --release -p monday-cli -- models download parakeet-v2
cargo run --release -p monday-cli -- --speech parakeet-v2 transcribe call.wav
```

Cohere Transcribe 2, Parakeet 110M, Moonshine and Whisper need the `transcribe` feature:

```sh
cargo run --release -p monday-cli --features transcribe -- models download cohere-v2-nano
cargo run --release -p monday-cli --features transcribe -- --speech cohere-v2-nano transcribe call.wav
```

S1-mini, the default dictation cleanup model, is 0.5 GB more. `cleanup1` (0.6 GB) tidies seven languages. `qwen2b` (1.3 GB) and `qwen4b` (2.7 GB) know more; pick one with `--model`. Try it from the command line with the `cleanup` feature:

```sh
cargo run --release -p monday-cli -- models download s1-mini
cargo run --release -p monday-cli --features cleanup -- cleanup "um so I need milk eggs and uh bread"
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

### Desktop app

Run `just run` from the repository root to build and start the Tauri app. See the [desktop app README](crates/monday/README.md) for prerequisites, development commands and features.

Closing the window hides it while recording continues. Click the tray icon to bring it back, or choose **Quit** from the tray menu to exit.

### Linux

Linux support targets Wayland with PipeWire. X11 is not supported.

- **Shortcuts.** On Wayland desktops with the XDG `GlobalShortcuts` v2 portal (KDE Plasma, GNOME 48+), Monday registers its global shortcuts automatically (`Ctrl+Alt+R`, `Ctrl+Alt+P`, `Ctrl+Alt+M`, `Ctrl+Alt+D`, `Alt+Super+V`, `Ctrl+Alt+E`, `Ctrl+Alt+S`, plus optional Cancel dictation), including hold-to-talk dictation, and **Settings → Shortcuts** opens your desktop's shortcut configuration dialog. On Hyprland (`GlobalShortcuts` v1), Monday registers the portal shortcut IDs (`app.monday.Monday:record`, `pause`, `mark`, `dictate`, `paste-last`, `command`, `change-mode`, `cancel`) for binding via `global` binds in `hyprland.conf`. On compositors without the portal, configure a custom shortcut in your desktop environment that runs `monday toggle`, `monday pause`, `monday mark`, `monday dictate`, `monday command`, `monday change-mode`, `monday cancel`, or `monday paste-last`. Monday must already be running; use the full path to the binary if your desktop cannot find it.

- **Validation.** On wrath (AVX2, KDE Plasma Wayland), synthetic speech passed offline transcription, two-track replay, and live PipeWire capture through a virtual microphone and system loopback, including speaker separation. The retired GPUI app's desktop toggle started and stopped recording, and its tray icon was visible in Plasma. These desktop UI checks have not been repeated for Tauri on Linux. The user subsequently confirmed physical microphone speech works. niri/DankMaterialShell remain untested.

- **Tray.** The Tauri tray uses libayatana-appindicator. Your desktop must provide a tray host; GNOME needs an AppIndicator extension. Launch `monday` again to open the running app's window.
- **System audio.** Monday records what plays on the chosen output through PipeWire. Microphone selection excludes output loopback devices, including when an input and output share a name. Under plain ALSA it can record the mic only.

### Android

Android is in progress. The Android app is the same Tauri app as the desktop one, recording the phone's microphone only. It is for in-person meetings, so every voice is split into speakers; none is "Me". The `android` dev shell has the SDK, NDK, emulator and `cargo-ndk`; the recipes enter it themselves.

```sh
just android-apk                   # debug APK for a phone (arm64-v8a), in target/android-apk/
just android-apk x86_64            # the same for the emulator
just android-install x86_64        # adb install it (the default is arm64-v8a)
just android-keystore              # create a local release keystore in ~/.config/monday/
just android-keystore debug        # optional: a shared debug keystore there too
just android-release               # release-signed APK for a phone (arm64-v8a)
just android-install-release       # adb install the release-signed APK
```

The debug APK installs as a separate app, "Monday Debug" (`app.monday.debug`), next to the release app. It keeps its own meetings, settings and models. It is signed with the shared debug keystore when `~/.config/monday/android-debug-keystore.properties` exists (or `MONDAY_DEBUG_KEYSTORE_PROPERTIES` points to one), so debug builds from any machine can update each other. Without it, Gradle's per-machine debug key signs it.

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

The Tauri app has separate Rust, frontend and Windows UI checks. See [its check instructions](crates/monday/README.md#checks).

## Deployment

### Windows installer

With the [build tools](#build), Node.js 22.12+ and [just](https://just.systems), run this from the repository root:

```sh
just installer
```

It builds Monday and writes `target/release/bundle/nsis/Monday_<version>_x64-setup.exe`. The first run downloads the installer tools.

- It installs for the current user, in `%LOCALAPPDATA%\Programs\Monday`, and needs no administrator rights.
- Uninstall from Windows Settings. Your meetings, recordings, models and settings stay in `%LOCALAPPDATA%\Monday`; delete that folder yourself if you no longer want them.
- The installer is not signed, so Windows SmartScreen may warn about it on another PC. Choose **More info**, then **Run anyway**.

There are no Linux packages yet. See "Deployment" in the [architecture document](docs/ARCHITECTURE.md) for what each platform needs.

## Licence

MIT. See [LICENSE](LICENSE).

The models are downloaded separately and keep their own licences:

- Parakeet TDT 0.6B v3 by NVIDIA, Ultra fine-tune by Moondream: CC-BY-4.0.
- Parakeet TDT 0.6B v3 and v2 by NVIDIA, ONNX exports by Ivan Stupakov: CC-BY-4.0.
- Orukeet by Oruk, from Parakeet TDT 0.6B v3 by NVIDIA: CC-BY-SA-4.0.
- Cohere Transcribe 2 and Cohere Transcribe 2 Nano by Cohere Labs: Apache-2.0.
- Parakeet TDT-CTC 110M by NVIDIA: CC-BY-4.0.
- Moonshine Base by Useful Sensors: MIT.
- Whisper by OpenAI: Apache-2.0, and MIT for Large v3 Turbo.
- Cleanup 1 by Spokenly, from Qwen3-0.6B by Alibaba Cloud: Apache-2.0.
- Qwen3.5 2B and 4B by Alibaba Cloud: Apache-2.0.
- Streaming Sortformer v3 by NVIDIA: OpenMDW-1.1.
- Silero VAD: MIT.
