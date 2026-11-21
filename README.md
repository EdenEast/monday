# Monday

A privacy-first meeting recorder and transcriber that runs fully on your device.

It records your microphone and your computer's audio as two tracks. It transcribes them live with a local model, then separates the remote speakers so the transcript shows who said what. Nothing leaves the machine by default.

Status: early skeleton. The engine drives the recording lifecycle, but it does not capture audio or transcribe yet. Windows is the first platform; Linux comes next, and Android later.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the design and its decisions.

## Crate layout

```
crates/
  core/      monday-core     Engine, domain model, pipeline seams. No UI or async runtime.
  desktop/   monday-desktop  Tray app: tray icon, Ctrl+Alt+R hotkey, on-demand GPUI window.
  cli/       monday-cli      Headless dev tool that drives the engine from a terminal.
```

- UIs talk to `monday-core` through one API: `Engine::start`, `Engine::send(Command)`, and a channel of `Event`s.
- The capture, VAD, transcription and diarization stages are traits in `monday-core`, with no implementations yet.

## Build

You need Rust (the version is pinned in `rust-toolchain.toml`; `rustup` installs it) and, on Windows, the MSVC build tools.

```sh
cargo build --workspace
```

The first build fetches GPUI from Zed's git repository, which takes a minute or two.

## Run

Desktop app. It starts in the tray with no window:

```sh
cargo run -p monday-desktop
```

- Press `Ctrl+Alt+R` to start or stop a recording.
- Left-click the tray icon, or use its menu, to open the window.
- Choose "Quit" from the tray menu to exit.
- Only one copy runs at a time. A second copy exits straight away.

CLI. It records until you press Enter, and prints engine events:

```sh
cargo run -p monday-cli -- record
```

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

On Windows, `crates/desktop/verify.ps1` drives the built desktop app with synthetic input and checks its log:

```powershell
cargo build -p monday-desktop
powershell -ExecutionPolicy Bypass -File crates\desktop\verify.ps1
```

It presses real global hotkeys, so leave the machine alone while it runs (about 15 seconds).

## Licence

MIT. See [LICENSE](LICENSE).
