# Monday app

Monday's Tauri app for desktop and Android: a React page over `monday-core`.

This README is for working on the app. For what it does, see the [user guide](../../docs/user/index.md). For setup and the rest of the repository, see [Development](../../docs/dev/development.md).

## Run

You need Node.js 22.12+ (or 20.19+), WebView2 on Windows (part of Windows 11), and the [prerequisites](../../docs/dev/development.md#prerequisites) for the rest of Monday. From the repository root, `just run` builds and starts it, and `just build` only builds it. `just run-debug` and `just build-debug` do the same in debug mode.

Without `just`, from this folder:

```powershell
npm.cmd ci
npm.cmd run tauri -- build --no-bundle -- --locked
..\..\target\release\monday.exe
```

For development, with the page reloading as you edit:

```powershell
npm.cmd run tauri -- dev
```

Only one copy can open a data folder at a time, so two engines cannot interrupt each other's recordings. Set `MONDAY_DATA_DIR` to run a test copy beside your own; see [Run without your own meetings](../../docs/dev/development.md#run-without-your-own-meetings).

## App structure

- `src-tauri/`: the Rust side. `state.rs` is what the UI knows, built from engine events. `shell.rs` owns it and the engine. `commands.rs` is everything the page may ask for. `views.rs` is everything the page is told.
- `src/`: the React page. It renders the latest `Overview`, and reads the transcript and notes when the meeting shown or its `revision` changes.
- `src/bindings.ts` is generated from `views.rs` by `cargo test` in `src-tauri`. Do not edit it.
- The page cannot name a file: dialogs and dropped files are handled in Rust. Its content policy allows no network.
- `src/agent.ts` is the UI SDK agent bridge. It runs inside the page, may only search and open meetings, and is connected to nothing outside. **Open best match** uses it.
- `src/themes/`: the built-in themes. [default.css](src/themes/default.css) lists every theme variable.

It is not a member of the root Cargo workspace, so building the rest of Monday needs no Node. It has its own `Cargo.lock`, started from the root one so both build the engine with the same dependencies.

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
node verify\verify.mjs --models "$env:LOCALAPPDATA\monday\models"
```
