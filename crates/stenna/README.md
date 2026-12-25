# Stenna app

Stenna's Tauri app for desktop and Android: a React page over `stenna-core`.

This README is for working on the app. For what it does, see the [user guide](../../docs/user/index.md). For setup and the rest of the repository, see [Development](../../docs/dev/development.md).

## Run

You need Node.js 22.12+ (or 20.19+), WebView2 on Windows (part of Windows 11), and the [prerequisites](../../docs/dev/development.md#prerequisites) for the rest of Stenna. From the repository root, `just run` builds and starts it, and `just build` only builds it. `just run-debug` and `just build-debug` do the same in debug mode.

Without `just`, from this folder:

```powershell
npm.cmd ci
npm.cmd run tauri -- build --no-bundle -- --locked
..\..\target\release\stenna.exe
```

For development, with the page reloading as you edit:

```powershell
npm.cmd run tauri -- dev
```

Only one copy can open a data folder at a time, so two engines cannot interrupt each other's recordings. Set `STENNA_DATA_DIR` to run a test copy beside your own; see [Run without your own meetings](../../docs/dev/development.md#run-without-your-own-meetings).

## Run on macOS

**macOS is experimental and not supported yet.** The code was written on Linux and has only had a short first try on a Mac. Use the list below to try it.

You need an Apple silicon Mac with macOS 14.6 or newer, and:

```sh
xcode-select --install
brew install cmake node just rustup
```

Homebrew's `rustup` is not on the PATH by itself; follow what it prints. Then, from the repository root, build `Stenna.app` and open it:

```sh
just run
```

The app is in `target/release/bundle/macos`. It has to be opened as an app, since macOS gives permissions to apps and not to a program started in a terminal.

macOS asks for three permissions, each when it is first needed. They are in **System Settings → Privacy & Security**:

- **Microphone**, for your own voice.
- **Screen & System Audio Recording**, for what the others say. macOS does not tell Stenna when this is off: the system track is then silent.
- **Accessibility**, to press ⌘V and ⌘C in other apps. Until then, dictated text is only copied. Try again after allowing it.

What differs from Windows:

- The shortcuts are the same, with ⌃⌥ for `Ctrl+Alt`. Paste last is ⌃⌥V.
- Text is always pasted with ⌘V. On a Dvorak layout the wrong key is pressed, so choose **Copy only** there.
- Every build is signed for this Mac only, and differently each time. After a new build macOS may ignore the Accessibility permission although its switch is on. Remove Stenna from that list and add it again. To avoid that, make a code signing certificate in Keychain Access and put its name in `APPLE_SIGNING_IDENTITY` when you build.
- The logs are in `~/Library/Application Support/stenna/logs/stenna.log`.

### First try

1. `just run` builds, and Stenna opens and downloads its models. `Stenna.app/Contents/Frameworks` holds each transcribe.cpp library once.
2. Refuse the microphone at the first prompt while recording. Within a second or two Stenna says the microphone is missing. Allow it in System Settings and start Stenna again.
3. Record a minute with a video playing. Both tracks have text, and playback works.
4. Connect headphones while recording. Both tracks go on.
5. Record with a USB interface or headset that has both a microphone and speakers as the output. The system track has the sound it plays, not your voice.
6. Choose that USB output in Settings → Recording, record, and unplug it. Stenna says the device is missing. Plug it back in, and the system track goes on.
7. Dictate into TextEdit and into Terminal. The old clipboard text comes back.
8. While dictating, click the mode's name on the overlay and pick another, then click the pill itself. Stenna never comes to the front, and the text still goes where you were typing.
9. Dictate with another app in full screen. The overlay shows over it and does not take the keys.
10. Select text and use command mode (⌃⌥E).
11. Close the window, then click Stenna in the Dock. The window comes back. Try the menu bar icon too.
12. If you use Claude, Codex or Obsidian, Stenna finds their commands when it is opened from the Finder.
13. Settings → Updates → **Releases page** opens the releases page in the browser.

### Check it from Linux

`just macos-check` compiles the macOS code with Clippy, in the flake's `macos` shell. It links nothing and runs nothing, so it finds type errors and not bugs.

## App structure

- `src-tauri/`: the Rust side. `state.rs` is what the UI knows, built from engine events. `shell.rs` owns it and the engine. `commands.rs` is everything the page may ask for. `views.rs` is everything the page is told.
- `src/`: the React page. It renders the latest `Overview`, and reads the transcript and notes when the meeting shown or its `revision` changes.
- `src/bindings.ts` is generated from `views.rs` by `cargo test` in `src-tauri`. Do not edit it.
- The page cannot name a file: dialogs and dropped files are handled in Rust. Its content policy allows no network.
- `src/agent.ts` is the UI SDK agent bridge. It runs inside the page, may only search and open meetings, and is connected to nothing outside. **Open best match** uses it.
- `src/themes/`: the built-in themes. [default.css](src/themes/default.css) lists every theme variable.

It is not a member of the root Cargo workspace, so building the rest of Stenna needs no Node. It has its own `Cargo.lock`, started from the root one so both build the engine with the same dependencies.

The design decisions behind this are in [ARCHITECTURE.md](../../docs/dev/ARCHITECTURE.md), mainly D3, D6, D21 and D22. The visual rules are in the [design language](../../docs/dev/design-language.md).

## Update app icons

Edit `src-tauri/icons/icon.svg`, or `icon-debug.svg` for debug builds, then run `npm run icons` from this folder.

The command regenerates the desktop PNG and ICO, all Android launcher sizes, the Android adaptive icon's layers, and the monochrome recording notification icon.

Debug builds use the debug icon in the tray and on Android. The favicon, app header and welcome screen use the release SVG directly, in every build.

## Checks

```powershell
npm.cmd run build        # type-checks the page
npm.cmd run test:import  # UI import lifecycle checks, using Edge or Playwright Chromium
npm.cmd run test:shell   # modes, notes, panels, phone drawers and Settings
npm.cmd run test:modes   # dictation modes, and the overlay's list of them
npm.cmd run test:themes  # themes and their contrast, CSS snippets and the accent colour
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`verify/verify.mjs` runs the built app on a folder of its own, with the real models and synthetic speech, and drives its real window, dialogs, tray and shortcuts. It uses no audio device. Leave the machine alone while it runs (about two minutes):

```powershell
npm.cmd run tauri -- build --debug --no-bundle -- --locked
node verify\verify.mjs --models "$env:LOCALAPPDATA\stenna\models"
```
