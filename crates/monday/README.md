# Monday

Monday's Tauri app for desktop and Android, with a transcript-first layout over `monday-core`. It uses the existing meetings, models and settings.

Only one copy can open a data folder at a time, so two engines cannot interrupt each other's recordings.

## Run on Windows

You need Node.js 22.12+ (or 20.19+), WebView2 (part of Windows 11), and what the [main README](../../README.md#build) lists: Rust, the MSVC build tools and CMake. With [just](https://just.systems), `just run` from the repository root builds and starts it, `just build` only builds it, and `just run-debug` / `just build-debug` do the same in debug mode. Without it, from this folder:

```powershell
npm.cmd ci
npm.cmd run tauri -- build --no-bundle -- --locked
..\..\target\release\monday.exe
```

For development, with the page reloading as you edit:

```powershell
npm.cmd run tauri -- dev
```

- On first run it downloads the models (about 1.1 GB) if they are missing.
- Closing the window hides it, and a recording goes on. Click the tray icon to bring it back. **Quit** is in the tray menu.
- **Import audio** or drop an audio file to start an import. The bottom bar shows transcription and speaker identification progress while you keep browsing. Cancel there to remove the unfinished import and keep the original file. Failures show the error with **Try again** and **Choose another file**. When it finishes, choose **Open meeting** in the bar.
- **Settings → Recording** turns on a chime when a recording starts and stops, and the reminder to let people know you're recording. The chime plays before capture starts and after it stops, so the recording leaves it out.
- `Ctrl+Alt+R` starts and stops a recording, `Ctrl+Alt+P` pauses it, and `Ctrl+Alt+M` marks a moment without switching windows. Change them in Settings.
- Choose Ollama, Claude or Codex in **Settings → Meeting notes**. Open a completed meeting to write a summary, decisions and action items from its transcript. Ollama running on this device can also write notes automatically.
- Edit the prompts in **Settings → Note templates**, or add your own. Pick the default there, or another one under a meeting's notes.
- Press ▶ on a line to listen from there. The line being heard is highlighted and the transcript follows. That opens the player below, which pauses, seeks and sets the playback speed. The speed is remembered. ✕ closes the player.
- **New** prepares a meeting: give it a title and write down what to bring. Both move into the meeting when you start recording.
- **My notes** are yours to type before, during and after a meeting. They are saved as you type, and writing notes with a model never changes them. Search, full exports and Obsidian include them; Copy recap leaves them out.
- The buttons at the top corners hide the sidebars. Drag the right one's left edge, or focus the divider and use the arrow keys, to resize it. Drag **Transcript** or **Speakers** by its header, or use its **⋯** menu, to move it to the other side.
- On a phone, swipe right for the list and left for the transcript, or use the buttons.
- On a phone, a meeting's **⋯** menu shares it through Android's share sheet: **Share notes and transcript** sends one Markdown file, and **Share with recordings** adds the recording, as `<meeting> mic.opus`. Send them to mail, chat, a cloud drive or another app.
- Search finds titles, transcripts and notes. A word matches words that start with it, and `"a phrase"` matches whole words in order. Filter with `tag:acme`, `speaker:ada` (`me` is you), `from:2026-03` and `to:2026-03-31`. Matches are marked in the transcript and the notes.
- Tag a meeting with a project or client under its title, or right-click it in the list (long-press on a phone). Tags appear under the search field; pick one to show only its meetings, as with a folder. It combines with a search.
- `monday.exe toggle`, `monday.exe pause` and `monday.exe mark` do the same to the running app.
- **Dictate into any app** with `Ctrl+Alt+D`. Hold it while you talk and let go to paste the text where you are typing. A short tap starts hands-free; tap again to finish. Escape cancels. A small overlay shows when it is listening and transcribing.
- **Settings → Dictation** picks the paste keys, a trailing space, pressing Enter, the overlay and where it sits, and how long the speech model stays loaded. `monday.exe dictate` and `monday.exe cancel` start, finish and cancel from a script.
- **Dictation modes** change how your words are written, by app. Everyday covers every app until you add others on the **Dictation** page, such as Chat for Slack. A mode types your exact words, tidies them in a style, or follows your own instructions. Each one has its own voice model and language model: one on this device, Ollama, or your own Claude, Codex or Gemini command. Monday says when a mode sends your words away.
- Press `Ctrl+Alt+S` while you dictate to see the modes, and again to move down the list. The whole dictation is written in the mode you end on. It is used once, unless **Keep the mode I pick** is on in Dictation settings. `monday.exe change-mode` does the same from a script.
- **Paste key per app**, in Dictation settings, adds an override for an application. Choose Ctrl+V, Ctrl+Shift+V, Shift+Insert or Copy only. It applies to dictation and Paste last. Change the choice beside an app or choose Remove to use the default again.
- In the application field, choose an open app from the dropdown or type a name, then choose its paste key and Add. The list refreshes each time you open it. Use an executable name on Windows, such as `WindowsTerminal.exe`, or a Wayland app ID on Linux, such as `org.wezfurlong.wezterm`. Names ignore case and the `.exe` or `.desktop` suffix. A short name such as `wezterm` also matches the last part of a Wayland app ID, and an exact match takes priority.
- Linux app detection uses `hyprctl` on Hyprland, `swaymsg` on Sway, `niri` on Niri and `kdotool` on KDE. These tools must be on Monday's PATH. Builds made in the Nix development shell retain the full path to `kdotool`, so KDE detection also works when launched outside that shell. Desktops that hide the focused app, including stock GNOME Wayland, use the default paste mode. Missing tools, failed queries and queries that take longer than 500 ms also use the default.
- **Settings → Models** downloads, switches and deletes every model in one place: the speech models (Parakeet, Cohere Transcribe 2, Moonshine and Whisper) and the language models that clean up dictation (S1-mini by Superwhisper, Spokenly Cleanup 1 and Qwen 3.5). It says which modes use each one.
- **Settings → Words** fixes names and jargon the model gets wrong, such as "cube ernetes" for Kubernetes, in meetings and dictation. Snippets, below them, turn a phrase such as "insert my address" into longer text when you dictate. A meeting transcribed before a word was added offers **Update transcript**.
- **Settings → Appearance** picks a theme from your list. **Browse** shows every theme and adds more to the list. See [Themes and CSS snippets](#themes-and-css-snippets) to make your own.
- The **Dictation** page lists your last 10 dictations, in memory only, with Copy and **Write again as…**, which writes one in another mode and copies it. `Win+Alt+V` pastes the last one again, and the tray menu can copy it.
- Windows does not let Monday paste into an app run as administrator. The text then stays on the clipboard, and the overlay says so.

## Themes and CSS snippets

The **Theme** list in **Settings → Appearance** starts with Default only. Choose **Browse** to see every built-in theme. **+** on a theme adds it to the list, and the tick takes it out again. **Use this theme** also adds it. Your own themes are always in the list.

Themes work as they do in Obsidian. Each one is a folder with a `theme.css`. On Windows your own are in `%LOCALAPPDATA%\Monday\themes`, and the folder button in **Settings → Appearance** opens them.

1. Choose **Browse**, open a theme, and choose **Make a copy to edit**.
2. Change `theme.css` in any text editor and save it.
3. Go back to Monday. It reads the file again when you return to its window.

A theme sets variables for light and dark. Leave out any you do not want to change:

```css
.theme-light { --background-primary: #fbf7ef; --text-accent: #1d5f6b; }
.theme-dark { --background-primary: #1b211e; --text-accent: #d4ec7a; }
```

- [default.css](src/themes/default.css) lists every variable. The names follow Obsidian's, so you can paste colours from a theme that sets those variables. A full Obsidian theme will not work unchanged, because Monday's window is built differently.
- A theme can hold any CSS, but the names of Monday's classes may change between versions. The variables will not.
- A `manifest.json` beside it may name the `author`.
- A theme with the same name as one of Monday's replaces it, except Default.
- A CSS snippet is one file in the `snippets` folder. Turn it on under **CSS snippets**. It goes on top of any theme. To change a variable in a snippet, set it under `.theme-light, .theme-dark`, because `body` is weaker than a theme.
- If your CSS hides something you need, choose **Reset appearance** in the tray menu, or run `monday.exe reset-appearance`, whether or not Monday is open. It turns your CSS off and keeps your files.

## Run it without your meetings

Set `MONDAY_DATA_DIR` to use another folder. It can run beside your own app. To record nothing either, replay two WAV files in place of the devices:

```powershell
$env:MONDAY_DATA_DIR = "$env:TEMP\monday-try"
$env:MONDAY_REPLAY_MIC = "mic.wav"
$env:MONDAY_REPLAY_SYSTEM = "system.wav"
..\..\target\release\monday.exe
```

While files are replayed, no device is listed, opened or played to.

## How it works

### Update app icons

Edit `src-tauri/icons/icon.svg`, or `icon-debug.svg` for debug builds, then run `npm run icons` from this folder.
The command regenerates the desktop PNG and ICO, all Android launcher sizes, the Android adaptive icon's layers, and the monochrome recording notification icon.
Debug builds use the debug icon in the tray and on Android. The favicon, app header, and welcome screen use the release SVG directly, in every build.

### App structure

- `src-tauri/`: the Rust side. `state.rs` is what the UI knows, built from engine events. `shell.rs` owns it and the engine. `commands.rs` is everything the page may ask for. `views.rs` is everything the page is told.
- `src/`: the React page. It renders the latest `Overview`, and reads the transcript and notes when the meeting shown or its `revision` changes.
- `src/bindings.ts` is generated from `views.rs` by `cargo test` in `src-tauri`. Do not edit it.
- The page cannot name a file: dialogs and dropped files are handled in Rust. Its content policy allows no network.
- `src/agent.ts` is the UI SDK agent bridge. It runs inside the page, may only search and open meetings, and is connected to nothing outside. **Open best match** uses it.

It is not a member of the root Cargo workspace, so building the rest of Monday needs no Node. It has its own `Cargo.lock`, started from the root one so both build the engine with the same dependencies.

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
node verify\verify.mjs --models "$env:LOCALAPPDATA\Monday\models"
```
