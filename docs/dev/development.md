# Development

How to build, run and check Monday from source. For how it is designed, see [ARCHITECTURE.md](ARCHITECTURE.md).

## Repository layout

```
crates/
  core/      monday-core     Engine, capture, VAD, ASR, diarization, storage. No UI or async runtime.
  cli/       monday-cli      Developer tool, not shipped: record, import, transcribe, notes, models, meetings.
  monday/    monday          The Tauri app for desktop and Android. Not a workspace member.
docs/
  user/      The user guide.
  .vitepress/  Builds the user guide into a website with VitePress.
  dev/       Architecture, design language and this guide.
```

- UIs talk to `monday-core` through one API: `Engine::start`, `Engine::send(Command)`, a channel of `Event`s, and `Engine::store()` for reads.
- Capture uses `cpal`: the mic, plus system audio through WASAPI loopback on Windows and PipeWire on Linux.
- Models run on `transcribe.cpp` from single-file GGUF models: Silero VAD, Parakeet, Sortformer for diarization, Cohere Transcribe 2, Moonshine and Whisper. Dictation cleanup runs on `llama.cpp`.
- The app has its own developer notes in [crates/monday/README.md](../../crates/monday/README.md).

## Prerequisites

- Rust. The version is pinned in `rust-toolchain.toml`; `rustup` installs it.
- On Windows, the MSVC build tools.
- On a Mac: Apple silicon, macOS 14.6 or newer, and Xcode's command line tools (`xcode-select --install`).
- CMake, to build libopus, transcribe.cpp, and (with the `cleanup` feature) llama.cpp. Installing [Ninja](https://ninja-build.org/) and setting `CMAKE_GENERATOR=Ninja` speeds up C/C++ builds on both Linux and Windows; [sccache](https://github.com/mozilla/sccache) is picked up automatically by `.cargo/cmake-cache.cmake` (with MSVC `/Z7` embedded debug info on Windows — note that Windows CMake caching requires `CMAKE_GENERATOR=Ninja`, since MSBuild ignores compiler launchers). If you build across multiple git worktrees, add their parent folder to `basedirs` in your `sccache` config (or `SCCACHE_BASEDIRS`) so `opusic-sys` — and Rust crates when `RUSTC_WRAPPER=sccache` is set — share cache hits across worktree paths. On Windows, keep the checkout's path under about 95 characters when using MSBuild: llama.cpp's build files nest deep enough to pass the 260-character path limit beyond that (or set `CARGO_TARGET_DIR` to a short folder).
- On Linux: pkg-config, PipeWire, ALSA and OpenSSL, plus clang for PipeWire's bindings. The Tauri app also needs WebKitGTK 4.1, GTK 3, gtk-layer-shell, libsoup 3 and libayatana-appindicator.
- For the app: Node.js 22.12+ and [just](https://just.systems).

On Linux with Nix, the flake's shell has all of these, with the Rust version from `rust-toolchain.toml`:

```sh
direnv allow        # or: nix develop
```

## Build

```sh
cargo build --workspace     # the core and the CLI
just build                  # the app (release)
just run                    # build and start the app
just build-debug            # the app (debug)
just run-debug
just build-debug-fast       # the app (debug, without llama.cpp)
just run-debug-fast
just installer              # the Windows installer
just appimage               # the Linux AppImage
```

## Nix

The flake builds Monday as a Nix package, and gives the development shells. `flake.nix` only lists its inputs. Everything else is in `nix/`, one [flake-parts](https://flake.parts) module per file, which [import-tree](https://github.com/vic/import-tree) loads. Files whose names start with `_` are plain Nix files that the modules import.

```
nix/
  args.nix                 pkgs with rust-overlay, the pinned Rust toolchain, and
                           the libraries the packages and the shell share
  shells.nix               the default, android and macos shells
  packages/monday.nix      the app (also the default package)
  packages/monday-cli.nix  the developer CLI, with the cleanup feature
  overlays.nix             overlays.default, adding the app
  formatter.nix            nix fmt
```

```sh
nix build                  # the app, in result/
nix run                    # build and start it
nix build .#monday-cli     # the developer CLI
nix fmt                    # format the Nix files
nix flake check            # check their formatting and lints
```

- The packages read their versions from the Cargo manifests, and their dependencies from `Cargo.lock` and `package-lock.json`. A dependency update needs no change in `nix/`, with two exceptions:
  - A git dependency in a `Cargo.lock` needs its hash in `outputHashes`.
  - The package builds with nixpkgs' Tauri CLI, not the one `package-lock.json` pins. A `tauri.conf.json` key that only a newer CLI knows breaks the Nix build.
- A new system library goes in `deps` in `nix/args.nix`, which both the packages and the shell use.
- The Rust version comes from `rust-toolchain.toml`, through [rust-overlay](https://github.com/oxalica/rust-overlay). After raising it, run `nix flake update rust-overlay` if the flake cannot find the new version.
- The tests do not run in the package build. CI runs them.

## The CLI

`monday-cli` runs the engine without a window. It is the quickest way to measure models and the pipeline.

It is a tool for developers, not part of Monday for users. Users get only the app. The commands they use, such as `monday dictate` or `monday paste-last`, are passed to the running app and are listed in the user guide.

Download the models once:

```sh
cargo run --release -p monday-cli -- models download
```

Other speech models download the same way, and `--speech` picks one for any command:

```sh
cargo run --release -p monday-cli -- models status
cargo run --release -p monday-cli -- models download parakeet-v2
cargo run --release -p monday-cli -- --speech parakeet-v2 transcribe call.wav
```

Dictation cleanup needs the `cleanup` feature:

```sh
cargo run --release -p monday-cli -- models download cohere-v2-nano
cargo run --release -p monday-cli -- --speech cohere-v2-nano transcribe call.wav
cargo run --release -p monday-cli -- models download s1-mini
cargo run --release -p monday-cli --features cleanup -- cleanup "um so I need milk eggs and uh bread"
```

Record from the default mic and speakers. Live lines print as they are transcribed. Press Enter to stop, and the labelled transcript follows:

```sh
cargo run --release -p monday-cli -- record
```

Other commands (`monday-cli --help` lists them all):

```sh
monday-cli record --seconds 60              # stop by itself
monday-cli record --replay mic.wav system.wav [--fast]   # replay files instead of capturing
monday-cli import memo.m4a                  # a recording as a meeting; Enter cancels
monday-cli transcribe call.wav --diarize    # one file, offline
monday-cli meetings                         # list meetings
monday-cli show 3                           # print a transcript
monday-cli export 3 [--text] [--out FILE]   # as Markdown or plain text
monday-cli finalise 3                       # process an interrupted or failed meeting
monday-cli search '"next quarter" tag:acme speaker:ada from:2026-03'
monday-cli tag 3 Acme                       # untag 3 Acme removes it
monday-cli tags
monday-cli notes 3 claude --prompt FILE     # write notes; try a prompt without saving it
monday-cli rewrite claude "make it shorter" # rewrite stdin, as command mode does
monday-cli retranscribe 3 [FROM TO]         # transcribe again, all or between two times
monday-cli detect-speakers 3 [FROM TO]      # find speakers again
monday-cli devices                          # list audio devices
monday-cli play clip.wav --device Steam     # play into a device, e.g. a silent loopback target
```

- `--data-dir DIR` or `MONDAY_DATA_DIR` uses another data folder.
- `MONDAY_LOG=info` (or `debug`) prints what the engine is doing, including live latency.

## Run without your own meetings

Set `MONDAY_DATA_DIR` to use another folder. The app then runs beside your own copy. To record nothing either, replay two WAV files in place of the devices:

```powershell
$env:MONDAY_DATA_DIR = "$env:TEMP\monday-try"
$env:MONDAY_REPLAY_MIC = "mic.wav"
$env:MONDAY_REPLAY_SYSTEM = "system.wav"
.\target\release\monday.exe
```

While files are replayed, no device is listed, opened or played to.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

After changing the Nix files, run `nix flake check`, and `nix build` to see that the package still builds.

CI runs these, [the app's checks](../../crates/monday/README.md#checks) except `verify.mjs`, and the Obsidian script test on every pull request, on Linux. It also runs the app's clippy on Windows, which is reported but not required. Each job runs only when its files change. The core and app jobs on Linux build in the Nix shell, so CI uses the same toolchain and libraries as `nix develop`. A change to the Nix files also runs `nix flake check`. See [ci.yml](../../.github/workflows/ci.yml).

Tests that need real models, test audio or audio devices are ignored by default:

```sh
# Models and test audio:
# Replace the paths with your own.
MONDAY_TEST_MODELS="$HOME/.local/share/monday/models" \
MONDAY_TEST_PAIR="$HOME/monday-test-data/pair" \
MONDAY_TEST_CALLS="$HOME/monday-test-data" \
cargo test --release -p monday-core --test with_models -- --ignored --test-threads 1

# A microphone:
cargo test -p monday-core --test devices -- --ignored
```

The test audio is not in this repository. `MONDAY_TEST_PAIR` is a folder with a synthetic two-track call: `mic.wav`, `system.wav` and `turns.csv` (who spoke when). `MONDAY_TEST_CALLS` holds `call-15m.wav` and `call-60m.wav` with their `.turns.csv` speaker turns. The header of `crates/core/tests/with_models.rs` lists every file the tests read.

The app has its own Rust, page and end-to-end checks. See [its checks](../../crates/monday/README.md#checks).

## User guide website

The user guide in `docs/user/` is published at https://edeneast.github.io/monday/. [VitePress](https://vitepress.dev) builds it. Its settings, sidebar and theme are in `docs/.vitepress/`.

```sh
just docs                       # serve it, reloading as you edit
cd docs && npm run build        # build it into target/docs/
```

- Add each new page to the sidebar in `docs/.vitepress/config.mts`, and as a card on the home page, `docs/user/index.md`. The build fails on a page missing from the sidebar, and on a dead link.
- Link between pages with relative `.md` links.
- The colours are the app's Default theme, copied into `docs/.vitepress/theme/monday.css`. Update them there when Default changes.
- `{.light-only}` or `{.dark-only}` after an image shows it in one colour scheme only.
- The logo is the app's own `icon.svg`. The config serves it from `crates/monday/src-tauri/icons/`, so there is no copy.
- The [Docs workflow](../../.github/workflows/docs.yml) builds the site for pull requests that change it, and publishes it from `main`.

## Release

The [Release workflow](../../.github/workflows/release.yml) builds the Windows installer and the Linux AppImage when a `v*` tag is pushed. It runs `just installer` on GitHub's Windows runner and `just appimage` on its Ubuntu 24.04 runner, then puts both files and their checksums in a draft GitHub Release. It also signs both files for the app's updater and writes `latest.json`, which installed copies read (ARCHITECTURE D28).

1. Set the new version in `Cargo.toml`, `crates/monday/src-tauri/Cargo.toml`, `crates/monday/src-tauri/tauri.conf.json` and `crates/monday/package.json`.
2. Update the lockfiles: run `cargo check` here and in `crates/monday/src-tauri`, and `npm install` in `crates/monday`.
3. Merge that to `main`, then tag it:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

4. Wait for the workflow, about 30 to 45 minutes. It fails at once if a file's version does not match the tag.
5. Open the draft on the Releases page, edit the generated notes, and publish it. Publish it as a normal release, not a pre-release: the updater and the app's **Download page** button use `releases/latest`, which skips pre-releases and drafts. Installed copies see the new version within a day, once it is published.

Each file has a build provenance attestation, so anyone can check that it came from this workflow:

```sh
gh attestation verify Monday_0.2.0_x64-setup.exe --repo EdenEast/monday
```

Running the workflow by hand from the Actions tab builds both files as workflow artifacts without creating a release. It signs them with a throwaway key.

### The update signing key

Updates are signed with one key pair, made once with `tauri signer generate`. The public key is in `crates/monday/src-tauri/tauri.conf.json`, under `plugins.updater.pubkey`. The private key and its password are the Actions secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. The maintainer keeps an encrypted copy of both in a private repository.

A tag fails before anything is published if the secret is missing or does not match the public key.

Anyone with the private key and password can push an update to every user. Lose them, and installed copies can no longer update: a new key means a new public key, which only a manual install brings.

## Screenshots

The README and user guide show screenshots. They are not in `main`. They live on the `media` branch, which has one commit and no history, and the docs link to them there.

- `just screenshots` takes them from the real app, run against demo data, into `target/screenshots/`. The clock and locale are fixed, so a rerun gives the same files until the UI changes.
- `just screenshots-publish` replaces the `media` branch with them and force-pushes it. It pushes nothing when the images have not changed.

To add one, add a step to `crates/monday/scripts/screenshots.mjs`, publish, then link it as `https://github.com/EdenEast/monday/raw/media/screenshots/<name>.png`.

## Android

The Android app is the same Tauri app, recording the phone's microphone only. The `android` dev shell has the SDK, NDK, emulator and `cargo-ndk`; the recipes enter it themselves.

```sh
just android-apk                   # debug APK for a phone (arm64-v8a), in target/android-apk/
just android-apk x86_64            # the same for the emulator
just android-install x86_64        # adb install it (the default is arm64-v8a)
just android-keystore              # create a local release keystore in ~/.config/monday/
just android-keystore debug        # optional: a shared debug keystore there too
just android-release               # release-signed APK for a phone (arm64-v8a)
just android-install-release       # adb install the release-signed APK
```

- The debug APK installs as a separate app, "Monday Debug" (`app.monday.debug`), next to the release app. It keeps its own meetings, settings and models.
- It is signed with the shared debug keystore when `~/.config/monday/android-debug-keystore.properties` exists, or `MONDAY_DEBUG_KEYSTORE_PROPERTIES` points to one. Debug builds from any machine can then update each other. Without it, Gradle's per-machine debug key signs it.
- On first launch the app asks for the microphone and notifications, then offers to download the models (about 850 MB).
- Import, **Save as…**, the export folder, the calendar, dictation, Obsidian, your own themes, and the Claude, Codex and Gemini providers are desktop only for now.

`monday-cli` also runs on a device or emulator over `adb`:

```sh
just android-emulator              # headless x86_64 emulator; leave it running
just android-push                  # build monday-cli and copy it over (arm64-v8a for a phone)
just android-run models download
just android-run transcribe speech.wav --diarize   # after: adb push speech.wav /data/local/tmp/monday/
```

To use a phone plugged into another machine, run its adb server with `adb -a nodaemon server start` there. Point this machine at it with `export ADB_SERVER_SOCKET=tcp:<that machine>:5037`. Both must run the same adb version.
