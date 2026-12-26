<p align="center">
  <img src="crates/stenna/src-tauri/icons/icon.svg" alt="" width="128" height="128">
</p>

<h1 align="center">Stenna</h1>

Stenna records your meetings, transcribes them, and writes the notes. It also lets you dictate into any app.

Recording and speech recognition run on your own computer. Notes and dictation can use a model on your computer too, or one you choose elsewhere. See [what can leave your computer](docs/user/privacy-and-data.md#what-leaves-your-computer).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://github.com/EdenEast/stenna/raw/media/screenshots/meeting-dark.png">
  <img src="https://github.com/EdenEast/stenna/raw/media/screenshots/meeting-light.png" alt="A meeting in Stenna: notes with a summary, decisions and next steps, beside the transcript.">
</picture>

## Why Stenna

- **Private by default.** Speech recognition, speaker detection and dictation all run on your device. It downloads only the models, and checks daily for a new version, which you can turn off.
- **Works with any call app.** Stenna records your microphone and your computer's audio. Zoom, Teams, Meet or a phone call through your computer all work, with no bot joining the call.
- **Knows who said what.** Your microphone is "Me". Other voices are told apart after the meeting, and you name them.
- **Use the AI you already have.** Run language models locally through Ollama, or use your own Claude, Codex or Gemini subscription. Stenna never holds an API key. See [what can leave your computer](docs/user/privacy-and-data.md#what-leaves-your-computer).
- **Built for reading.** A calm transcript layout, with dyslexia-friendly fonts and adjustable spacing.
- **Open source.** MIT licensed.

## Features

### Meetings

- Live transcript while you record, from the tray or a global shortcut.
- Pause, resume, and mark moments.
- Import recordings from a phone or voice recorder.
- Name speakers, merge them, and fix lines by hand.
- Play back from any line, at adjustable speeds.
- Search every transcript and note, with tags and filters.
- A summary, decisions and action items, linked to the lines they came from. Written by Ollama, Claude, Codex or Gemini.
- Your own notes beside the transcript.
- Calendar matching, export to Markdown, and notes in your Obsidian vault.

### Dictation

<img src="https://github.com/EdenEast/stenna/raw/media/screenshots/dictation.png" alt="Stenna's Dictation screen, with recent dictations and a practice box.">

- Hold a key, speak, and let go. The text is pasted where you are typing.
- Modes per app, such as a casual style for chat and a formal one for email. Each mode can use a local model, Ollama, Claude, Codex or Gemini.
- A small local model tidies filler words and punctuation.
- Command mode rewrites selected text from a spoken instruction.
- Fixes for names the model gets wrong, and snippets that expand a phrase.

### Everywhere

- A choice of speech models, including multilingual ones.
- Themes and CSS snippets that work as in Obsidian.

## Platforms

- **Windows:** fully supported.
- **Linux:** Wayland with PipeWire. Tested on KDE Plasma.
- **macOS (experimental):** Work in progress, and not supported yet. Not in the releases. See [Run on macOS](crates/stenna/README.md#run-on-macos).
- **Android (experimental):** Work in progress. The first release is desktop only. Android records in-person meetings with the phone's microphone.

## Quick start

Download Stenna from the [Releases page](https://github.com/EdenEast/stenna/releases/latest):

- **Windows:** `Stenna_<version>_x64-setup.exe`. The installer is not signed yet, so SmartScreen may warn you. Choose **More info**, then **Run anyway**.
- **Linux:** `Stenna_<version>_amd64.AppImage`. It needs glibc 2.39 or newer, such as Ubuntu 24.04. Make it executable with `chmod +x`, then run it.

On first run, the setup guide offers to download the speech models. The default setup is about 850 MB.

See [Install Stenna](docs/user/install.md) for more detail.

### Build from source

On Windows, install [Rust](https://rustup.rs), the Visual Studio C++ build tools, [CMake](https://cmake.org/download/), [Node.js](https://nodejs.org) 22.12+ and [just](https://just.systems). Then, from the repository root:

```sh
just installer
```

Run the installer it writes to `target/release/bundle/nsis/`.

To build and start Stenna without installing it, on Windows or Linux:

```sh
just run
```

On Linux with Nix flakes, `nix run github:EdenEast/stenna` builds and starts it.

See [Install Stenna](docs/user/install.md) for Linux setup.

## Learn more

- [User guide](https://edeneast.github.io/stenna/): meetings, notes, dictation, shortcuts and themes.
- [Privacy and your data](docs/user/privacy-and-data.md): what leaves your computer, and where your data lives.
- [Development](docs/dev/development.md): build, test and contribute.
- [Architecture](docs/dev/ARCHITECTURE.md): how Stenna works, and why.

## Bugs and security

Report bugs on [GitHub Issues](https://github.com/EdenEast/stenna/issues). To report a security problem privately, see [SECURITY.md](SECURITY.md).

## Licence

Stenna is MIT licensed. See [LICENSE](LICENSE).

The models are downloaded separately and keep their own licences. See [Models](docs/user/models.md#licences).
