# Stenna — Architecture

How Stenna is built, and why. Each decision has a number (D1, D2, …) that code comments refer to, so numbers are never reused or renumbered. Notes marked **Built** record what implementation settled or changed. Items under **Open questions** are not settled.

Keep this document true to the code. When a change alters a decision, update that decision in the same change.

## Goal

A privacy-first, open source meeting recorder and note taker. It runs fully on device.

- Records your microphone and your computer's audio.
- Transcribes live with a local model (Parakeet).
- After the meeting, separates the remote speakers and lets you label them, so the transcript shows who said what.
- Writes meeting notes from the labelled transcript: with a local model, or with the user's own Claude, Codex or Gemini subscription if they choose.

It is an open source alternative to Granola.

## Overview

```
                ┌──────────────────────── desktop app (one process) ───────────────────────┐
                │                                                                          │
                │  tray icon ─┐                                                            │
                │  hotkeys ───┼──► commands ──► stenna-core Engine ──► events ──► Tauri page  │
                │  React ─────┘                      │                              (opt.)  │
                └────────────────────────────────────┼─────────────────────────────────────┘
                                                     │
  mic ─────► capture ─► resample 16k ─► VAD/chunk ─► transcribe ─┐
                 │                                               ├─► SQLite (segments)
  system ──► capture ─► resample 16k ─► VAD/chunk ─► transcribe ─┘
                 │
                 └──► Opus writer (one file per track)

  after stop:  system track ─► diarize (Sortformer) ─► attach speakers to segments ─► Ready

  when Ready:  labelled transcript ─► notes provider (Ollama, or claude / codex / agy on request) ─► SQLite (notes)
```

## Decisions

### D1. Platforms: Windows first, cross-platform by design

- Windows is the first implemented platform.
- Linux is second. macOS came later, and is experimental and not supported yet (D29).
- The Android app is an on-device recorder (mainly mic, for in-person meetings) running the same Rust core. Android blocks capturing most call apps' audio, so it is not a call recorder.
- Every OS-specific piece (audio capture, tray, hotkeys) sits behind a trait or in the desktop crate, so other platforms add an implementation rather than change callers.
- Consequence of Android: the core crate must not depend on desktop-only crates.
- **Built (Linux):** Wayland with PipeWire. X11 is not supported. The platform differences stay small: the tray and global shortcuts (D3), PipeWire loopback (D15), and a shared filter for PipeWire device listing and name lookup (D17). A Nix flake gives the development shell and builds the app as a package (Deployment (Nix)). Recording, live transcription and speaker separation are checked on KDE Plasma Wayland, with synthetic speech and a real microphone. Other compositors are untested.
- **Built (Android):** the Tauri app (D6) records the mic only. The phone sits among the speakers, so no voice is "Me". The mic feeds the system track, the one diarization splits into speakers, as an import does (D19), and the mic track stays silent. Lines read "Room" until speakers are known. It records, transcribes and processes on an x86_64 emulator and on a phone, including through a Bluetooth headset's mic.
- **Built (Android CLI):** `stenna-cli` cross-compiles for `x86_64` and `arm64-v8a` with `cargo-ndk`, from the flake's `android` shell, and runs over `adb`.
  - `transcribe-cpp` is built with `shared` on Android, because `transcribe-cpp` 0.6.0's static link manifest emits Linux `stdc++` and `pthread` on Unix. CMake builds unversioned `.so` files (`libtranscribe.so`, `libggml.so`, `libggml-cpu.so`, `libggml-base.so`) linked against the NDK's static C++ runtime, and `crates/core/build.rs` stages them into `jniLibs/<abi>/` for the APK and `transcribe-libs/` for `adb push`.
  - Android has no XDG data folder, so `DataDir::default_root` is `None` there. The app passes its own folder, as `--data-dir` does.

### D2. Capture: two separate streams

- The microphone and the system output (loopback) are captured as two separate tracks and kept separate end to end.
- The mic track is labelled "Me" without any model. Diarization only has to split the system track into remote speakers.

### D3. Product shape: tray app with an optional window, one process

- The app lives in the system tray by default.
- The window can be opened from the tray and closed again without stopping a recording. By default closing hides it; **Settings → Performance → Release window memory when closed** (`release_window_memory`) destroys the main `WebView` on close and recreates it on reopen, restoring its last size and position. The dictation overlay `WebView` destroys itself after 30 s idle.
- Global shortcuts control recording.
- **One process.** The engine runs on its own threads. The tray, the shortcuts and the window share Tauri's main event loop. This matches Meetily's shape and needs no IPC.
- **Built:**
  - UI state lives in one plain-Rust `AppState` that applies engine events, so its rules are unit-tested; the window only renders it (D21).
  - Window buttons, the tray and shortcuts all become `Command`s sent by the shell, so only the shell talks to the engine.
  - First run opens the setup guide, which offers the download (D9). Once setup is done or skipped, a start with the speech model missing downloads it and opens the window to show its progress.
  - The tray uses Stenna's app icon in its original colours when idle. It is tinted red while recording, blue while paused, amber while processing or downloading, and green while dictating. Its tooltip says what is happening.
  - Errors, failed processing and a missing device are shown in the window, which opens if it is closed.
  - A second launch with an argument (`stenna toggle`, `pause`, `mark`, `dictate`, …) is forwarded to the running copy, which turns it into an input like any other. A plain second launch opens the window. This is the way to bind a key where no global shortcut is available.
- **Built (Linux, Wayland):**
  - Before GTK starts, Stenna sets its program name (the GTK 3 Wayland app id) to `app.stenna.Stenna` and prepares the matching desktop entry and icon. This lets the compositor show Stenna's icon even for source builds and before shortcut setup. GTK application bus registration stays disabled so isolated test instances can coexist.
  - The tray uses libayatana-appindicator. A desktop with no tray host (plain GNOME without an AppIndicator extension) shows no icon; launching `stenna` again opens the window.
  - Wayland gives global shortcuts only to the compositor. Where the XDG `GlobalShortcuts` portal exists (KDE Plasma, GNOME 48+, Hyprland), Stenna registers its shortcuts through it (`hotkeys/portal.rs`). When running unsandboxed without an installed `.desktop` file, Stenna writes a `NoDisplay=true` `app.stenna.Stenna.desktop` entry under `$XDG_DATA_HOME/applications` and registers `app.stenna.Stenna` via `org.freedesktop.host.portal.Registry`, so `xdg-desktop-portal` accepts `CreateSession` and KDE's `kglobalacceld` stores it as a normal component (component names ending in `.desktop` are reserved for static launcher services). Elsewhere the user binds a key to the commands above.

### D4. Meeting notes: Ollama on the device, or the user's own subscription

- Notes are lists of short Markdown items, in the sections the template declares, written from the labelled transcript of a `Ready` meeting. The general template's sections are Summary, Decisions and Action items.
- **Providers.** There are four, and none is on by default:
  - **Ollama**, through its own API (`/api/chat`). This is the local option. Ollama's OpenAI-style API is not used: it keeps a small default context window and silently drops the start of a long transcript. The own API takes `num_ctx`, which Stenna sizes from the transcript (about three characters a token, plus room for the reply, from 8,192 to 131,072 tokens). `think` is off, so thinking models spend nothing on it.
  - **Claude** and **Codex**, by running the user's installed `claude` (Claude Code) or `codex` command. They sign in with the user's own account, so notes count against their subscription, not API billing, and Stenna never holds a key. Each runs once in an empty scratch folder: `claude -p` with no tools, MCP servers, user settings or saved session; `codex exec` in a read-only sandbox, `--ephemeral`. The transcript goes in on stdin, because Windows limits a command line to about 32,000 characters. On Windows they start without a console window.
  - **Gemini**, by running the user's `agy` (Google Antigravity) command, as dictation modes do (D27): every tool denied by a hook and deny rules, the schema in the message, the request on stdin. `agy` keeps a copy of the transcript on the computer, which Stenna cannot delete all of, so settings and the meeting's button say so. Stenna takes each request, failed ones too, out of `agy`'s list of conversations; the CLI waits for that before it exits. Checked on Linux: `agy` 1.6.3 took an hour-long transcript (about 9,500 words, 57,000 characters) on stdin and answered with notes in 13 s.
  - Rejected for notes: embedding llama.cpp. It means a heavy C++ build and a model download of several gigabytes, for the same result Ollama gives. D24 later embeds it for small dictation models. Also rejected: the Anthropic and OpenAI APIs with the user's own key. They bill per token, and the user would rather use the subscription they already pay for.
- **When notes are written.** By default, only when the user clicks **Write notes** on a meeting. Notes for an hour-long import keep a local model busy for minutes, right after the import itself took a while, so that is not the default. The user can turn on writing them as soon as a meeting becomes `Ready` (`auto_notes`). That applies only to Ollama at a loopback address (`localhost`, `127.0.0.0/8`, `::1`). The address is all Stenna checks; the selected model decides whether Ollama forwards the request to its cloud (below). An Ollama on another computer counts as remote. A remote provider writes notes only when the user clicks **Send to Claude**, **Send to Codex**, **Send to Gemini** or **Send to Ollama**. Stenna judges Ollama by its address, not its model: a local Ollama can forward a cloud model's requests to Ollama's servers, so the user guide warns to use a local model before turning on automatic notes.
- **The prompt.** What the model is asked is in two parts:
  - Fixed rules, sent as the system prompt (`Layout::system`), built from the template's sections: how to read the transcript lines, the JSON key for each section, and the rules every section follows. Write only what the transcript says, leave a list empty when nothing fits, put each point in one section, keep items to one to three sentences, write in the transcript's language, and write each item as Markdown without a bullet of its own, using formatting only when it helps. The rule names no formatting, since a small model copied a `**bold**` example into every item. A section marked as tasks also gets what a task is: work someone said they would do, work clearly assigned to someone, not just asked about, or work the group agreed must be done, starting with who does it if the transcript says. The rules live here, not in each template, so an edited template cannot lose them, and there is no worked example with a name for a small model to copy.
  - The template's prompt, sent as the user message. It may use `{{TITLE}}`, `{{DATE}}`, `{{SPEAKERS}}` and `{{TRANSCRIPT}}`, which are replaced by plain text substitution, as in Murmure. A prompt without `{{TRANSCRIPT}}` gets the transcript before its first section, or at the end if it has none, since notes are useless without it. The built-ins put the transcript before their sections too, so the section instructions are what a small model reads last. Unknown placeholders are left as written.
- **Sections.** A template declares its sections with `## Heading` lines (`notes::layout`). A heading that ends in `(tasks)` holds tasks: they go to People's action lists and become Obsidian `- [ ]` tasks. The mark is removed before the prompt is sent.
  - A template with no `## ` line gets the classic three, Summary, Decisions and Action items (tasks), under the keys `summary`, `decisions` and `actions` that prompts written before sections name. So every older prompt works unchanged. One that already used `## ` lines for layout now declares sections; the editor and user guide say so.
  - Sections are read from the template as written, before the placeholders are filled, so a title or a transcript line can never add one. There may be one to eight, and a heading must not be empty or repeat another, ignoring case. A bare `##` line is an empty heading, so trimming a prompt on save cannot turn one into text, and a byte order mark at the start of a file is ignored, so it cannot hide the first heading. The check runs on save and each time notes are written, since a file can be edited by hand and the CLI's `--prompt` never goes through save; a bad template gives a readable error and sends nothing.
  - The JSON keys are generated, never the user's text: `s1`, `s2`, …, with a slug of the heading when it is plain ASCII with a letter, such as `s2_candidates_answers` (lower case, apostrophes dropped, other runs of symbols as one `_`, at most 40 characters). Numbered keys keep reading order where JSON keys get sorted.
  - Why sections, rather than three fixed lists for every template: a job interview has no decisions, and a small model invents some to fill the list. Three or four lists that match the meeting are easier to sort into. Rejected: fixed lists plus extra sections, which gives a small model the most lists to fill and repeat itself across.
- **Templates.** A template is a named prompt, in Markdown. Four are built in: General (Summary, Decisions, Action items), 1:1 (What we discussed, Feedback and advice, Next steps), Job interview (Candidate's answers, Candidate's questions, Role and process, Next steps) and Design review (Outcome, Proposal, Concerns and open questions, Action items). Each has exactly one task section. Job interview is written for either side, since "Me" may be the interviewer or the candidate, and it never rates the candidate. Standup and Client call were built in until sections came; a saved default of either falls back to General, and their notes keep their items.
  - The user edits them, and adds their own, in Settings. The editor starts a new one from the general prompt, inserts placeholders at the cursor, and asks before dropping unsaved changes. **Restore default** only fills the editor, so nothing changes until **Save**.
  - Each is a Markdown file that is written whole, by rename, and is read each time notes are written, so an edit applies at once. `note-templates/one-on-one.md` replaces a built-in prompt; saving the built-in text again, or a blank file, goes back to it. `note-templates/own-<number>.md` is one of the user's own: its name as a `# heading`, then the prompt. Only a single `#` is the name, so a file that starts with a `## ` section keeps it. An id (`one-on-one`, `own-<number>`) is parsed before it names a file, so the page cannot reach another one. A built-in keeps its id when it is renamed: Job interview is still `interview`.
  - The general template keeps the file it had before there were templates, `notes-prompt.md` in the data folder. The CLI has only this one.
  - `notes_template` in settings is the default, and what automatic notes use. A meeting's notes panel can pick another, and starts from the one its notes were written with, which is stored with them (`notes.template`). A template that was deleted leaves its notes as they are.
  - Not built in: a follow-up email. Notes are lists of one-line items, each linked to the transcript, and an email is none of these.
  - `stenna-cli notes … --prompt FILE` tries a prompt without saving it as a template.
  - Checked: a prompt asking for French action items only gave that with Claude. `qwen3.5:2b` kept to actions only but answered in English, so small models follow a custom prompt less closely.
- **Showing when data leaves the device.** Choosing Claude, Codex or Gemini for meetings shows a line that names Anthropic, OpenAI or Google, and Gemini's adds that Antigravity keeps a copy. The button in a meeting's summary dialog names where the transcript goes. While a remote provider writes, the meeting says the transcript was sent. Every set of notes records who wrote it, shown as "Written by claude-opus-5-5 (Claude)". For Claude, the model is the one Claude Code names on the reply itself (`--verbose`), since its usage totals also count a small side model; Codex and Gemini do not report one, so they show the model that was chosen, or just "Codex" or "Gemini".
- **Structured output.** Each transcript line goes to the model as `[segment id] m:ss Speaker: text`. The model must answer with JSON that follows a schema built from the sections (`Layout::schema`): one list of `{text, sources}` for each. Ollama's `format`, Claude Code's `--json-schema` and Codex's `--output-schema` all enforce it. `agy` only follows a schema through a tool, and its tools are off, so it gets the schema in the message instead. Codex requires every field to be required, with no extra fields. The reply is still checked: only the sections' keys are read, a missing one counts as an empty list, since `agy` does not enforce the schema, and sources the meeting does not have are dropped, so a model cannot invent one. A list marker or a checkbox (`[ ]`, `[x]`) in front of an item is dropped, since each item is a list item already and its section decides whether it is a task, but Markdown such as `**bold**` stays. Notes stored before sections lose such a checkbox in the migration too. A reply with no notes is an error, "the model found nothing for this template's sections" when every list came back empty, and the notes the meeting had are kept.
- **One thread.** The engine's notes thread writes notes one meeting at a time and owns the `NotesSetup`: the provider, whether notes are written without asking, and with which template. `Command::UseNotes` changes it, `Command::WriteNotes` asks for one meeting with one template, and the processor sends it each meeting that becomes `Ready`. Ollama's request runs on a helper thread and the commands are child processes, so quitting abandons the request or kills the command at once.
- **Storage and editing.** Notes are stored with the meeting (`notes`, `note_items`, `note_sources`), each item with its section's heading, whether that section holds tasks, and the segment ids it came from, for source links. Items keep the template's order. A note keeps the sections it was written with, whatever its template says later. Items once had one of three kinds; a migration rebuilt `note_items` with headings, keeping item ids so sources and search stay. The engine can edit an item (`Command::EditNote`): blank text removes it, and editing its text keeps its sources. The app does not offer this yet. Writing notes again replaces them all; if they were edited, the app asks first.
- **Showing them.** The summary panel shows the notes read-only, as one Markdown document in the same live preview as My notes: a `###` heading for each section, items as a list, and tasks as checkboxes that cannot be ticked there. Headings are escaped, since they come from templates, and the live preview hides the backslashes. The first section's heading is left out when it is "Summary", which the panel already says. Each item's source links sit after it, as widgets. Search terms are marked only inside item text, as the notes search matches within one item.
- **Export.** The notes go above the transcript (D20), with each section under its heading. Items are Markdown already, so only headings, which come from templates, are escaped. When an export folder is set, a meeting is saved again once its notes are written.
- **Built and measured** (Windows, a 37-second text-to-speech standup with 11 lines): Ollama `qwen3.5:2b` took 6.2 s and `granite4.1:3b` 14.2 s; Claude Code took 5.6 s and Codex 8.4 s. All four returned a summary, decisions and action items with sources on the right lines. The small local models repeat themselves more and sometimes put a decision under actions. Missing commands, a stopped Ollama, an unknown model and a refused model all show a readable error.
- Settings: `notes_model` (a `LanguageModel`, unset by default, so notes are off), `auto_notes` (off by default) and `ollama_url` (defaults to localhost on desktop, unset on Android). The store accepts any provider name for notes: its first `CHECK` listed only three and refused Gemini, so a migration rebuilt the table. The default template is `notes_template`, and prompts are their own files, above. A model is chosen where it is used, not in Settings (D30). An older file's `notes`, `ollama_model`, `claude_model`, `codex_model` and `gemini_model` become `notes_model` when it is read.

### D5. Transcription passes: live pass is final (provisional)

- VAD cuts each stream into speech chunks on pauses. Each chunk is transcribed live. That text is the transcript.
- Raw audio is always saved (D10), so a "re-transcribe with a bigger model" pass can be added later without redesign.
- **Built: transcribing again on request.** A `Ready` meeting can be transcribed again with the speech model in use, or for all of it another one (D30): all of it, or a stretch of lines the user picks (`Command::Redo` with `Redo::Transcript`, `stenna_core::redo`). It runs in the processor's queue, so one heavy model job runs at a time.
  - The audio is read back from the tracks and goes through the recording's own VAD and transcriber (`SpeechPath`), so the new lines read like recorded ones.
  - A stretch is widened until no line on either track crosses its edges, so no line is cut in two. Each track is read with up to 250 ms of audio either side, so edge words are not clipped, but never into a line that stays.
  - Speakers and their names are kept. The old system lines serve as speaker turns, and each new word takes the speaker of the old line it overlaps, as diarization does. New mic lines that repeat the system track are dropped (D16).
  - The meeting stays `Ready`, and the old lines are swapped for the new ones in one transaction. A failure, a shutdown or a crash leaves the transcript as it was, so nothing needs recovering. Notes keep their text but lose links to the lines replaced.
  - Measured on Windows (release, CPU) with a 48 s two-voice text-to-speech import: the whole meeting took 3.2 s, and one line took 1.7 s, including model loading. Both gave the same text and speakers as the import, with no clipped or doubled words at the edges.
- **Built: detecting speakers again.** The speakers of a `Ready` meeting can be found again, for all of it or a stretch (`Command::Redo` with `Redo::Speakers`). It runs in the same queue, and the meeting stays `Ready`, so its notes are kept.
  - The system track's stretch is diarized afresh, with the same margins as transcribing again, and each word gets the speaker it overlaps. Lines are split where the speaker changes, as after a recording.
  - The diarizer numbers its speakers anew. Each number is matched to the meeting's speaker it shares the most time with, so that speaker keeps their name. A number left over becomes a new speaker, and a speaker left without lines is removed. All of it lands in one transaction.
  - Diarizing a stretch on its own gives the model a fresh start, so it can tell voices apart that the whole-meeting pass mixed up.
  - Measured on the same import, with the speakers named and two lines given to the wrong speaker by hand: detecting speakers from 00:24 to the end put both back, kept both names, and left the earlier lines alone. The whole meeting took 1.6 s.
- Diarization runs after the meeting and attaches speakers to existing segments.
- **Built: correcting a line by hand.** On a `Ready` meeting, each transcript line can be edited (`Command::EditSegment`). Blank text is refused. The line is marked `edited`, and its word timings are dropped, because they no longer match the text.
  - Rules from the word list (D23) skip edited lines, so the user's text is not rewritten.
  - Detecting speakers again does not split an edited line. It goes to the speaker who said most of its words.
  - Transcribing a stretch again replaces edited lines in it too; the window says so first.
- In the window, each line has a menu: edit the text, transcribe this line again, or pick a stretch to transcribe again or detect speakers in, starting at that line. The stretch ends at a line the user picks, or at the end with "To the end". The meeting menu holds transcribing the whole meeting again, detecting speakers again, and delete. Delete is also in the right-click menu of the meetings list.
- **May change** after real use. The alternative is a fast live draft plus an automatic higher-quality final pass.

### D6. UI: one Tauri app on desktop and Android

- Desktop and Android use the same Tauri app (D21). Android, built with Tauri 2's Android support. The React page and the Tauri commands are shared, so there is one UI to keep up.
- Android still needs some Kotlin: the foreground service and notification that keep a recording running, and the microphone permission. It is a small Tauri plugin inside the app's own Android project (`src-tauri/gen/android`): `RecorderPlugin` and `RecordingService`. `src/recorder.rs` drives it where the desktop drives the tray. The service runs with the microphone type while recording or paused, and with the data-sync type while a meeting is processed or models download.
- A Bluetooth headset's mic records nothing until its voice link (SCO, or LE Audio's voice channel) is on, and opening the mic does not start it. So before capture starts, `src/recorder.rs` looks up the chosen mic's `AudioDeviceInfo` id and `BluetoothMic.kt` makes that headset the communication device, waiting up to 3 s for it. The mic test in settings turns the link on the same way, and switching mics mid-recording moves it before the engine opens the new mic. The link is released once the mic is no longer in use: when the service leaves the microphone type or stops, when a start fails, or when the mic test stops or plays back. While it is on, the headset plays in call quality. It needs Android 12; older versions are unchanged. Tested on a phone with OnePlus Buds Pro 3.
- Debug builds install as "Stenna Debug" (`app.stenna.debug`, from `debugApplicationIdSuffix` in `tauri.android.conf.json`), beside the release app, with a light version of its icon. They keep their own data. An optional shared debug keystore, like the release one, lets debug builds from any machine update each other.
- `src-tauri` is a library with a mobile entry point (`lib.rs`); `main.rs` only calls it on desktop. `cfg(desktop)` keeps the tray, the single-instance lock and plugin, and the window's close-to-hide off Android. Global shortcuts are off through `OWN_SHORTCUT`.
- At phone width the modes sit along the bottom, and the sidebars are drawers over the note. `shell.tsx` picks the layout from the window's size, on desktop too.
- A person's own notes are a column on the meeting (`my_notes`), apart from the notes a model writes. Notes for a meeting that has not started are a draft in the window's local storage, and move into the meeting when recording starts.
- The window hides what the phone cannot do, from `settings.mobile`: system audio and the output device, shortcuts, file import, **Save as…**, the export folder, and the Claude, Codex and Gemini notes providers (they run command-line tools). Android's file dialogs return `content://` addresses, not paths, so import and save need more work there.
- The meetings, models and settings live in the app's private folder (`app_data_dir`). The microphone and notification permissions are asked for at launch.
- Rejected: Kotlin with Jetpack Compose, calling the core through UniFFI bindings. It would feel more native, but it means a second UI and a bindings crate.
- Rule: the core crate never depends on a UI library. Each UI is a thin shell over the core's command and event API.

### D7. Speakers are labelled per meeting; no voice profiles

- Diarization yields "Speaker 1, 2, …" for each meeting, and the user names them after the meeting.
- No voice fingerprints are stored between meetings. Voice prints are biometric data.
- May be revisited later as an opt-in feature. Nothing in v1 depends on it.
- **Built:** the meeting view shows "Me" and "Speaker N" (or the given name). The user can rename speakers, merge one speaker into another, and move a single line to another speaker, which covers the merge and split errors the S3 measurements (D8) predict on real calls. Moving a line does not re-split it; a line with two voices stays whole. Names live only in that meeting's rows.

### D8. Inference: transcribe.cpp (GGUF) for speech, diarization and VAD

- All three stages run on **transcribe.cpp** (`transcribe-cpp` crate) from single-file GGUF models, CPU only:
  - Speech-to-text: Parakeet TDT 0.6B v3 (Ultra fine-tune, v3, v2, Orukeet), Cohere Transcribe 2 (and Nano), Parakeet 110M, Moonshine Base, and Whisper (Large v3 Turbo, Large v3, Small, Base).
  - Diarization: Streaming Sortformer (Nemotron-3 Diarization Q8_0 GGUF), on the system track only.
  - VAD: Silero VAD v6.2 F32 GGUF.
- Each stage sits behind a small trait (`Transcriber`, `Diarizer`, `Vad`).
- **Two copies of ggml.** On desktop, llama.cpp (D24) and transcribe.cpp each contain a version of ggml under the same names. Linked into one program, one of them runs on the other's version, and on Linux an early build crashed. So on desktop transcribe.cpp is built as shared libraries with their own ggml (`dynamic-backends`), and picks the fastest processor backend at run time. On Linux, `.cargo/config.toml` also hides llama.cpp's copy, and `crates/core/build.rs` puts the libraries next to the program. The AppImage keeps them in its `usr/lib` instead (Deployment (Linux)). On Android, transcribe.cpp is built with `shared` (not `dynamic-backends`) so CMake links the NDK's static C++ runtime and emits unversioned `.so` libraries staged into `jniLibs/<abi>/` by Gradle's `BuildTask` (D1).
- **Moved from ONNX Runtime (`parakeet-rs` / `ort`) and DirectML (#23).** Stenna originally ran Parakeet 0.6B, Sortformer and Silero on ONNX Runtime via `parakeet-rs` (with an optional Windows DirectML GPU setting, off by default), and added transcribe.cpp for Cohere, Moonshine, Whisper and Parakeet 110M. Benchmarks comparing ONNX Runtime against transcribe.cpp on CPU showed 6–12× faster model loads, 42–70% lower private working set (290 MB less each for Parakeet and Sortformer), a 3.7× smaller Sortformer download (109 MB vs 402 MB), and equal accuracy (0.00% WER on synthetic S3-format speech; 0.01% DER delta over 15 minutes of streaming diarization at 3.4× lower peak RSS). Dropping ONNX Runtime removes `parakeet-rs`, `ort`, `DirectML.dll`, `android-ort`, and the prebuilt Nix ONNX fetch, leaving one speech engine everywhere.
  - DirectML was retired with ONNX Runtime; it was off by default and barely faster than CPU on desktop (RTF 0.032 vs 0.041). GPU offload via transcribe.cpp's Vulkan backend is left as separate future work.
- **Original S3 baselines** (synthetic LibriSpeech data; "S3" in later notes):
  - Chunked transcription runs at 3–4% of real time per track with 4 threads, and two tracks still run far faster than real time. Text appears about 1 s after speech ends.
  - Word error rate when chunked: 1.90% (mic), 2.28% (system). Silero VAD beats a simple energy VAD (3.9%).
  - Sortformer streaming: 5.43% DER at 15 min, 6.56% at 60 min, 0% speaker confusion, 100% of remote words on the right speaker.
- Rules for the `asr` and `diarize` modules:
  - **Always chunk.** Whole-file transcription fails above about 4.4 minutes, and the base model silently drops sentences on long inputs.
  - Use one transcriber thread with one shared model, fed chunks from both tracks in order.
  - Use Sortformer's streaming `feed()`/`flush()` API for long meetings. Adjacent turns of one speaker across window edges are merged.
  - Capture needs a streaming resampler to 16 kHz mono.
  - Pin `transcribe-cpp` exactly.
- **Built:**
  - **Chunk length.** A chunk ends after 500 ms of silence. Once it is 15 s long, a 200 ms pause (a breath) ends it. At 30 s it is cut at the least speech-like frame of its last 2 s. So a monologue shows up every 15–30 s, usually at a sentence break, instead of being split mid-sentence at a fixed 20 s. The cost is latency on long monologues; short turns are unaffected.
  - **Speakers are numbered by first appearance**, so "Speaker 1" is whoever talked first.
  - **Word times.** Parakeet and Cohere give them. Whisper and Moonshine do not here, so a meeting line where two people talk goes to one of them.
  - **Dictation's microphone has its own thread and an unbounded queue** (`dictation::Mic`), open from the moment dictation is asked for. The dictation thread may be busy for longer than any fixed queue: it loads models, transcribes everything again for a new voice model, and writes earlier dictations again.
  - **Compact models, measured** on FLEURS dev clips (read speech, same computer; 40 in English, 20 in each other language). English word errors: Cohere 2 Nano (335 MB) 2.7%, Whisper Base (85 MB) 6.4%, Parakeet 110M (135 MB) 6.5%, Moonshine Base (77 MB) 6.7%. In German, Spanish and French, Cohere 2 Nano makes 3–4% errors and Whisper Base 11–28%. Parakeet 110M runs at about 100 times real time, Moonshine Base 65, Cohere 2 Nano 41 and Whisper Base 31.
  - Left out: Cohere Transcribe 1 (replaced by 2), and Whisper Medium and the English-only ones, which have better choices beside them. Whisper Tiny makes 11% errors in English and 45% in French. Moonshine Tiny writes "You" for silence. Canary 180M Flash turns other languages into English unless told the language, which Stenna does not ask for. Granite Speech 470M writes no capitals or punctuation. SenseVoice Small has its own licence, and Cohere 2 Nano does better in Japanese.
- **Sortformer's licence, reviewed.** The model is NVIDIA's Nemotron 3 Diarization, under OpenMDW-1.1. It allows any use, commercial included, places no limits on what the model or its output is used for, and asks for nothing until the model is redistributed: then a copy of the licence and its notices must go with it. Stenna downloads the unmodified file from Hugging Face on the user's computer, so it owes nothing beyond the credit it shows. Bundling or mirroring the file would change that. The licence ends for anyone who sues claiming the model infringes a patent or copyright.
- Still open: accuracy on real calls (expect speaker merge/split fixes in the labelling UI), and slower laptop CPUs (and whether a Vulkan GPU backend helps there).

### D9. Models download on first run

- The installer is small. The first-run setup offers to download the chosen models, and verifies each checksum. The default speech setup is about 850 MB.
- This is the only network call made by default, and it sends no user data.
- Models are pinned by URL + SHA-256 in a manifest compiled into the app.
- Downloads: about 740 MB for Parakeet Ultra Q8_0 GGUF, 109 MB for Sortformer Q8_0 GGUF, and 1.2 MB for Silero VAD F32 GGUF.
- Credit the CC-BY-4.0 models in the app.
- **Built:** the manifest holds Sortformer and Silero (`models::SHARED`) and a choice of speech models (`models::SpeechModel`): Parakeet Ultra, Parakeet TDT v3 and v2, Orukeet, Cohere Transcribe 2 (and Nano), Parakeet 110M, Moonshine Base and Whisper — all single-file GGUF models for transcribe.cpp (D8). Another accent or language is a download, not new code. Each goes to `models/speech/<id>`. Ultra used to live in `models/asr`, from before there was a choice; on start, the app and the CLI rename that folder into place. The user picks one in Settings, downloads it there, and can delete any but the one in use. The engine carries the choice into each recording, import and dictation. Files go to `models/` in the data folder. A download writes `<file>.part`, resumes it with an HTTP range request (Hugging Face's CDN honours it), and renames it only after size and SHA-256 match. So a file under its final name is always verified, and retrying after any failure is safe. The HTTP client is `ureq` (blocking, no async runtime) with rustls.

### D10. Audio is kept, compressed, and deletable

- The mic and system tracks are stored as separate Opus files (roughly 15 MB per hour per track).
- Keeping audio enables playback, re-transcription and re-diarization.
- Each meeting can be deleted. Not built yet: an optional setting that deletes audio after N days and keeps the text.
- **Built:** tracks are Ogg Opus at 48 kHz (Opus's native rate) with the device's channels, mono or stereo, at 32 kbps per channel. A device at another rate (for example 44.1 kHz) is resampled to 48 kHz. One Ogg page is closed and flushed every second. The encoder is libopus through the `opus` crate, a C dependency built with CMake: there is no mature pure-Rust Opus encoder yet.

### D11. Storage: SQLite + audio folder

- One SQLite database holds meetings, transcript segments, speakers, notes and tags, with full-text search (FTS5) over transcripts and notes.
- Audio files live in a folder next to it, one folder per meeting.
- SQLite works on Android too, so the schema is shared.
- **Built:** `rusqlite` with bundled SQLite (FTS5 included). The default data folder is `stenna` under the OS's local data directory: `%LOCALAPPDATA%\stenna` on Windows, `~/Library/Application Support/stenna` on macOS, and `$XDG_DATA_HOME/stenna` (normally `~/.local/share/stenna`) on Linux. It holds `stenna.db`, `models/`, and `audio/<meeting>/{mic,system}.opus`. Stenna does not read or migrate data from its earlier name, Monday (`monday/monday.db`), nor its old Tauri/Android identifiers, Linux portal app id, or Obsidian markers; it starts empty. An import in progress writes `audio/import-*.opus.part` (D19). The store keeps audio paths relative to it. Each actor (engine, transcriber, processor, UI reads) opens its own connection; the database runs in WAL mode, so readers never block the writer. Schema changes are numbered migrations recorded in `PRAGMA user_version`. They run with foreign keys off, so one can rebuild a table that others reference (SQLite cannot change a `CHECK` in place), and foreign keys are checked before they commit. The bundled SQLite turns foreign keys on by default, so the store turns them off for migrating and on again after. Words are stored with their times, so diarization can split segments after a restart. Deleting a meeting removes its rows first, then its folder; a folder left behind is swept on the next start.

### D12. Concurrency: dedicated threads and bounded channels

- The core uses plain `std` threads per pipeline stage, connected by bounded channels.
- No async runtime in the core. Inference and audio gain nothing from async, and plain threads bind easily to Android.
- The audio callback only copies samples into a channel. It never blocks, allocates heavily or locks.
- If transcription falls behind, chunks queue up; audio is never dropped, because the Opus writer is fed before the transcriber.
- **Built:** the speech-chunk queue is the one unbounded channel. A track worker must never wait on the transcriber, or the bounded capture queue behind it (512 buffers, about 5 s) would fill and drop audio. If transcription falls behind, chunks wait in memory instead. Threads: engine (commands), capture control, one worker per track, one transcriber, one processor for post-stop work, and a download thread when needed.

### D13. Recording starts manually

- A recording starts only when the user asks: from a shortcut, the tray, the window or a calendar event. There is no meeting detection and no auto-record.
- The tray icon changes while recording. An optional sound plays on start and stop.
- A recording can be paused and resumed (D18).
- **Built in the Tauri app:** two settings, both under **Settings → Recording**.
  - **Start and stop sounds**, off by default. A rising chime plays before a recording starts and a falling one after it stops, on the output chosen in settings. They are made in code (`chime.rs`), so there is no sound file.
  - **The chimes are kept out of the recording by time.** Loopback records the output, and the mic hears the speakers (D15). So the start chime plays to its end, plus 0.4 s of silence for the device and the room, before `Command::StartRecording` is sent. The stop chime plays on `Event::RecordingStopped`, which the engine sends once capture has stopped. The silence is a margin, not a measurement: an output that lags more than that, such as some Bluetooth headsets, can still let the end of the start chime in.
  - **One start at a time.** `AppState::starting` is set when a start is asked for, and cleared by `RecordingStarted` or an engine error. Until then another start does nothing and the Start buttons are disabled. Otherwise a second press in the time the engine takes to open the devices would play a chime into the recording. A start that is bound to fail, because the models are missing, plays no chime. Playback stops right before capture starts, so a meeting played during the chime is not recorded.
  - No chime plays while files replace the devices, or as the app quits.
  - Rejected: trimming the chime from the system track. The mic hears it too, and the start would need to know where the chime landed in each track. Playing it on a path loopback skips does not exist on every platform, and per-app capture is not built.
  - **Recording reminder**, on by default. While a recording lasts, the live panel says "Let people know you're recording" until it is dismissed. The dismissal belongs to the recording in `AppState`, so the next recording shows it again. It is in the window only, so a recording started from the tray or a shortcut with the window hidden shows it once the window is opened.

### D14. Crash safety: audio and transcript survive

- Audio is written to disk in small chunks as it arrives.
- Each transcript segment is committed to SQLite when produced.
- On startup, a meeting left in `Recording` state is marked `Interrupted` and can be finalised (diarized) normally.
- **Built and tested with a real kill:** after `taskkill /F` at 25 s, both tracks decoded to 24.99 s, the committed segments were there, and finalising made the meeting `Ready`. An interrupted meeting's end time is its longest track. Speech in a chunk that was still open at the crash has audio but no text, until the meeting is transcribed again (D5).
- **Built:** quitting while a meeting is processing stops once its transcription drains; the meeting stays `Processing` and is processed again on the next start.
- **Built (D18):** a crash while paused loses nothing from before the pause. On pausing, each track ends its open speech chunk, so its text is committed, and closes its Ogg page early. The pause stays open in the store with no length; finalising gives the meeting an end time from its audio and the known pauses.

### D15. Capture uses `cpal`

- `cpal` captures the mic, and captures system audio through WASAPI loopback by opening the output device as an input.
- The same crate covers Linux and Android later.
- **Measured before building** (`cpal` 0.18.2, Windows). Opening the output device with `build_input_stream` turns on loopback. Mic and loopback run together with no dropped buffers, at under 1% of one core.
- Rules for the `capture` module, learned from that test:
  - **Fill loopback silence.** Loopback sends no packets while nothing plays (gaps of 3 s or more). The writer adds silence wherever timestamps jump by more than 5 ms. For live transcription, the capture thread must also add silence on a timer, not only when the next packet arrives.
  - Use cpal's callback timestamps on the shared clock. Loopback timestamps mark when sound reaches the device.
  - Rebuild the stream when the default device changes. cpal reports the old stream as invalid (twice per switch) and does not follow the new default. Debounce the event.
  - Resample. Devices vary (48 kHz stereo float here, 44.1 kHz mono on others).
  - System audio follows the Windows volume slider. **Built: no normalisation is needed.** At −27 dB the S3 pair still transcribes at 2.56% WER (2.28% at full level; 3.13% at −40 dB), and the 15-minute call diarizes at 5.48% DER (5.43%). Silero, Parakeet and Sortformer are all robust at these levels.
  - Loopback records everything, including Stenna's own start and stop sounds. The chimes play before capture starts and after it stops (D13).
  - Flush WAV/Opus headers early and every second, so a killed recorder keeps its audio.
- Still open: drift over 30 minutes or more (short runs suggest under about 35 ppm), unplugging a device mid-recording, and the mic-vs-system offset when using speakers.
- Fallback if needed later: the `wasapi` crate, which also allows per-process capture.
- **Built (Linux):** cpal's PipeWire host. An input stream on a sink sets `stream.capture.sink`, so it records what plays there, like WASAPI loopback, and no capture code changed. PipeWire's timestamps use `CLOCK_MONOTONIC`, the same clock as `Stream::now`, so the meeting clock works unchanged. Its "default" devices follow the system default themselves. Under plain ALSA there is no loopback: the system track reports no device.
- **Built:**
  - Silence is filled by a pure `Timeline`. Sample counts are trusted within a run, and the track re-anchors at a discontinuity (a buffer more than 5 ms after the previous one ends). When no buffer has arrived for 100 ms, a timer fills silence up to "now minus 50 ms", so live chunks are not held up. Drift therefore never inserts silence mid-speech.
  - Samples are never dropped. The ~30 ms tail that WASAPI holds back lands just before the next sound instead of at its true place.
  - A device-change error schedules one rebuild after a 250 ms debounce, on the current device with that device's format. Tested by switching the default output twice mid-recording: one rebuild per switch, and speech on the new device was transcribed. A missing device is retried every second, and the track gets silence meanwhile.
  - Channels are averaged to mono for transcription.

### D16. Speaker bleed: dedupe in v1, echo cancellation later

- With speakers instead of headphones, the mic also hears remote voices, so their words could appear twice and be labelled "Me".
- v1 drops a mic segment when it overlaps a system segment in time and its text closely matches. This is pure Rust and unit-testable.
- **Built:** a mic segment is dropped when at least half of it overlaps system speech, and at least 60% of its words appear, in order, in the system words within one second of it. Own speech mixed with some bleed stays. It runs after the meeting, so echoes still show up in the live view.
- If dedupe is not enough in real use, add WebRTC echo cancellation on the mic, using the system track as the reference signal.

### D17. Settings live in one file and apply without a restart

- Settings hold the user's choices: devices, shortcuts, who writes meeting notes (D4), dictation (D22–D27), appearance, and the folder ready meetings are saved into (D20). They open from the tray menu and from the main window.
- They are stored in `settings.json` in the data folder.
- A missing file means the defaults. A missing field keeps its default and an unknown one is ignored, so files from other versions still load. A damaged file falls back to the defaults and shows a problem. Saving writes a temporary file and renames it.
- The desktop crate owns the file. Settings that only the core can apply reach it as commands, so Android can store its settings its own way.
- **Built:**
  - Settings only render `AppState` and send the changed settings to the shell. The shell applies them, saves them, and reports back through the state.
  - Devices are chosen by name, or "System default", which follows the system's default device (D15). On PipeWire, the lists leave out cpal's own follow-the-default devices, and the microphone list leaves out outputs, which cpal also offers as inputs for loopback. A chosen device that is unplugged stays chosen and shows "not connected"; capture retries it as for any missing device. `Command::UseDevices` applies a change at once. A recording in progress restarts capture on the new devices against the same meeting clock, so no pause is recorded and the tracks get a moment of silence while the devices open. A missing device is retried as at the start of a recording. If capture cannot start at all, the recording pauses and the error is shown, as when a resume fails. A paused recording moves when it resumes. Settings has a microphone test (`capture::mic_test`) that opens the chosen mic, shows its level and format, and plays back its last 5 s, so a mic can be checked before switching to it. The output is both the loopback source and where meeting audio plays.
  - A device name matches exactly first, then as part of a name, so "Speakers" does not pick "Speakers (2)".
  - A shortcut is recorded from a key press and must include Ctrl, Alt or the Windows key, since a global shortcut takes the key from every app. A shortcut another app owns is refused and the old one kept. While the window waits for a key press, no shortcut acts. The defaults are Ctrl+Alt+R to record and Ctrl+Alt+P to pause; a settings file without the pause shortcut gets the default.
  - The notes provider and `auto_notes` reach the engine as `Command::UseNotes` and apply at once (D4). So does the default template. The prompts are separate files, because they run to many lines.
  - The start and stop sounds and the recording reminder are on/off settings (D13).
  - **Portable export and import (`settings_bundle.rs`, desktop only):** Settings → Storage exports a versioned JSON file containing any chosen combination of portable settings (with appearance and reading preferences), dictation modes, and the word list. Secret calendar subscription links (`calendar-links.json`), machine-local paths (`export_folder`, `calendar`, `calendar_file`), per-install flags (`setup_completed`), and embedded Ollama URL credentials are never exported and are preserved from local settings on import. Importing validates the file in Rust and stages it under a token so the page never handles file paths; partial settings overlay onto the current settings, modes remap IDs around live and recent dictations, and replacing the word list refixes past meetings. Words and Modes also offer scoped Export and Import actions using the same file format.

### D18. Pausing stops capture and the meeting clock

- Pause and resume come from the tray menu, the window's header and a global shortcut, or `stenna pause` where there is none (D3).
- **Pausing stops capture.** The cpal streams are dropped, so the devices are released and the system shows the microphone as unused. Nothing is captured, written or transcribed on either track until resume starts capture again into the same track workers.
- **Meeting time is recorded time.** The meeting clock (`clock::MeetingClock`) stands still while paused. Resuming moves its origin forward by the pause. So the audio files, segment times and playback agree with each other without knowing about pauses, and seeking a track needs no mapping.
- **The clock measures the pause.** A pause's length is how far resuming moved the origin, so the recorded time and the stored pauses always add up to the meeting's wall-clock length. The time spent stopping and starting capture counts once, as recorded time.
- **Each track learns of a pause in order.** Once capture has stopped, the engine sends each track channel a pause marker (`capture::Feed::Paused`), which follows every buffer captured before the pause. The worker settles on it: it pads the track to the pause point, ends the open speech chunk and flushes its Ogg page. So no transcript line spans a pause, however quickly the recording resumes.
- Capture starts from a point on the meeting clock (`CaptureSource::start`'s `from`). On resume that is the pause point, and cpal drops frames captured before it, so a stream's first buffer never brings in sound from the pause. Measured on Windows: the first mic buffer after resuming at 3 s landed at 3.036 s.
- The store keeps each pause (`pauses` table): where it happened on the meeting clock, and how long it lasted in wall-clock time. The transcript shows a mark there, such as "Paused for 4:12". A meeting's length stays wall-clock time, with the paused part shown beside it.
- A recording keeps its devices across a pause, unless the user picks others meanwhile. If capture cannot start again at all, the recording stays paused and the error is shown. A device that is missing is not such a failure: as at the start of a recording (D15), capture starts anyway, the track gets silence, a notice says the device is missing, and capture retries every second.
- The pause shortcut is registered even while nothing is recording, like the recording shortcut. It then does nothing.
- Pausing a paused recording, or resuming one that is capturing, does nothing, so a repeated key press is harmless.
- Rejected: keeping the streams open and discarding buffers. It is simpler, but the microphone stays in use during a private moment. Also rejected: keeping wall-clock time and writing silence for the pause. Long pauses would fill the files and the diarizer with silence.

### D19. An audio file can be imported as a meeting

- For recordings made elsewhere, such as on a phone or a voice recorder. The window's **Import** button, a file dropped onto the window, and `stenna-cli import <file>` all send `Command::ImportFile`.
- **Drag and drop:** files dropped on the window are handled in Rust, so the page never names a path (D21).
- **Formats:** WAV, MP3, M4A/AAC, FLAC, Ogg Vorbis and Ogg Opus. Symphonia (pure Rust, MPL-2.0) reads every container and codec except Opus, which it cannot decode. An Ogg Opus file goes through the libopus reader Stenna's own tracks use (`audio::decode`). That reader also takes an Ogg Opus file Symphonia refuses because its last page is torn, and conceals a damaged packet with libopus's packet loss concealment, so later audio keeps its timing. Opus in another container (such as MP4) is refused with a clear message.
- **The file becomes one track: the system track.** Diarization already splits that track into speakers, so all of an import's speakers come from Sortformer and there is no "Me". Processing, dedupe (a no-op without a mic track), playback and labelling need no change.
- **The track is mono: a mix of every channel.** Speech can be in any channel (a centre channel, one side of a phone call), and speech and diarization are mono anyway. Keeping stereo would double the file for a channel no stage uses.
- **Same speech path as a recording.** The mono 48 kHz track is written as Ogg Opus and fed through `pipeline::SpeechPath`, the same resampling, VAD and chunking a track worker uses, then the same transcriber, so an import reads like a recorded meeting.
- **All or nothing until it is a meeting.** The import writes `audio/import-<process>-<time>.opus.part` and keeps its transcript in memory. Only when the whole file is transcribed does one transaction add the meeting (as `Processing`), its track and its segments, and move the track into the meeting's folder. A cancel, a failure or a crash before that leaves no meeting. A start removes scratch tracks not written to for ten minutes; an active import writes every few seconds, so a CLI started during a desktop import leaves it alone. No new meeting state and no schema change were needed.
- **Then diarization, through the processor queue,** like a stopped recording, so only one diarizer runs at a time. The import's `Control` goes with the job: cancelling stops diarization too and deletes the new meeting. The control records a user's cancel before stopping the work, so a cancel followed at once by quitting still deletes the meeting. Quitting without a cancel leaves the meeting `Processing`, and it is processed again on the next start, like any other. If the cancelled meeting cannot be deleted, it is marked `Failed` and the import reports a failure rather than a cancel.
- **Progress** is how far through the file the decoder has read, by bytes. Transcription keeps pace with decoding, so this tracks the real work. Then the usual `Processing` progress covers diarization.
- **One import at a time.** A second request is refused until the first has sent its last event. An import may run while recording; each loads its own transcriber.
- **A client follows its own import.** `stenna-cli import` ends on events for the meeting `Imported` named, so a meeting left `Processing` by an earlier run, processed meanwhile, is not mistaken for it.
- **Time:** an import has no wall clock of its own. It ends when the file was last modified, usually when the recorder stopped, and starts its length before that. Its title is the file name.
- **Built and measured** (Windows, release build, CPU): a 47.6 s two-voice text-to-speech conversation, encoded with FFmpeg as MP3, M4A (AAC), FLAC, Ogg Opus and WAV, and with libvorbis as stereo Ogg Vorbis. Every one landed `Ready` with the correct text and the right speaker on all 15 lines, in about 4.5 s including model loading. Cancelling during transcription and during diarization both left no meeting. With a meeting left `Processing`, `stenna-cli import` printed its own meeting while the old one also became `Ready`. Small real fixtures in `crates/core/tests/fixtures` keep every format, and files cut short, under test.
- **Known limit:** FFmpeg's experimental built-in Vorbis encoder (`-c:a vorbis -strict -2`) writes files that Symphonia's Ogg reader ends after about 7 s, with garbled audio. Files from libvorbis, which FFmpeg uses by default, import fully.

### D20. A meeting exports as Markdown or plain text

- One meeting can be copied, or saved as Markdown or plain text, from the meeting view (**Copy Markdown**, **Copy text**, **Save…**). `stenna-cli export <meeting>` prints or writes the same.
- `stenna_core::transcript` holds the rules every view shares: speaker names ("Me", the name, "Speaker N", or "Remote" before diarization), `m:ss` timestamps, and where pauses sit between lines. The window, the CLI and the export all use them, so a saved transcript reads like the one on screen.
- **Markdown:** a `#` title, one line with the UTC start, the length and the speakers, then `## Transcript` with one paragraph per line, as `**[m:ss] Name:** text`. A pause is an italic line. Text that Markdown would read as formatting is backslash-escaped. A meeting with notes (D4) has `## Notes` before the transcript: who wrote them, then a `###` heading for each section the template declares, with its items as a list and tasks as `- [ ]` items, leaving out empty ones.
- **Plain text:** the same content without markup, one line per transcript line. Notes come first, then a `Transcript` line.
- **Save…** suggests a file name such as `2026-11-22 1400 Standup.md`: the date first so a folder sorts by time, and the title with characters Windows refuses replaced by `-`. A `.txt` name saves plain text, and any other name saves Markdown.
- **Export folder:** when one is chosen in settings, the shell saves each meeting as Markdown into it once it becomes `Ready`, and again once its notes are written, such as into an Obsidian vault. The same file is replaced if the meeting becomes `Ready` again (a retry), as long as its title has not changed. The write goes through a temporary file. A failure shows as a problem; the meeting itself is unaffected. Later renames are not exported again on their own; **Save…** writes a fresh copy.

### D21. Tauri is the desktop and Android app

- `crates/stenna` is a React page in a Tauri window, with a transcript-first layout. D6 holds: the app is a thin shell over the core.
- **App-owned modules.** The app owns `state`, `library`, `settings` and `single_instance`, along with its shortcut and tray rules.
- **One app instance per data folder.** Two engines on one folder are not safe: a start marks any `Recording` meeting `Interrupted`, and both would process the same `Processing` meeting. Each instance takes the same lock file. With `STENNA_DATA_DIR`, the app locks that folder instead, so a test copy can run beside the user's app.
- **Outside the root workspace.** Building it needs Node and, on Linux, WebKitGTK. `cargo build --workspace` must need neither. It has its own `Cargo.lock`, started from the root one.
- **State flow:** the bridge thread applies each engine event to `AppState`, and pushes a small `Overview` (meeting list, recording, processing, settings, problems) to the page. Transcripts are not pushed. The page reads the open meeting from the store when the `Overview`'s revision changes, which includes every live line, since a line is stored before its event. So live and past meetings take one path.
- The engine and `AppState` have separate locks, and neither is taken while holding the other. `Engine::send` can wait for the engine, which can wait for the bridge thread to take an event, which needs the state. The bridge thread never waits for the main thread, so quitting can join it there.
- **The page is not trusted with files or the network.** It calls a fixed set of commands that take ids. File dialogs and drops are handled in Rust, and the content policy allows only the page itself. The UI SDK agent bridge is inside the page, limited to searching and opening meetings, and registered with nothing.
- **Playback belongs to Rust.** A meeting takes a moment to open and its device too, so each request has a number and only the latest may start (`player.rs`). Pausing or finishing closes the device. Starting a recording stops playback, which would otherwise be recorded as the computer's audio.
- The data types the page gets are generated from Rust (`ts-rs`), so they cannot drift.
- **One player for the whole meeting.** Playing a line seeks to it and plays on. Both tracks are mixed, so both sides of a call are heard (`audio::mix`), and decoded half a second ahead of the device, so a long meeting is never in memory. The line that started last is the current one: there is always exactly one, also when people talk over each other. The player's place goes to the page in its own small event ten times a second, since an overview is too much for that. Opening another meeting stops it, because the controls belong to the meeting on screen.
- **Speed keeps pitch.** `audio::stretch` is WSOLA in plain Rust, about a hundred lines. `playback_speed` in settings holds the speed, in percent, for every meeting. A stream has one speed, so a change starts another where the last one was. Rejected: the page's own `<audio>` element, which keeps pitch by itself but would need the two tracks mixed into a file, and cannot use the output chosen in settings.
- `STENNA_REPLAY_MIC` and `STENNA_REPLAY_SYSTEM` replay WAV files through the whole app. `verify/verify.mjs` uses them to check the real app with real models and no audio device.
- **Themes are stylesheets, as in Obsidian.** The built-in ones are part of the page (`src/themes/`). The user's own are `themes/<name>/theme.css` and `snippets/<name>.css` in the data folder. The page asks for their text and never for a path, and may add a theme only as a new folder there. They go into adopted stylesheets, which ignore `@import`, and the content policy stops them from loading anything off the network. The page reads the folders again when its window gets focus, so no file watcher is needed.
- **The way back from bad CSS is outside the page.** A theme can hide any control, so the tray menu's **Reset appearance** and `stenna reset-appearance` turn the user's CSS off.
- **Theme compatibility.** The legacy theme setting is preserved in existing files.

### D22. Dictation: speak into any app

- The Tauri app only. A shortcut (`Ctrl+Alt+D` by default) dictates into whichever app has focus. Hold it to talk and let go to paste. A short tap (under 300 ms) starts hands-free, and another tap finishes. Escape (Windows only; Wayland does not let Stenna see it), the overlay's ✕, or a cancel shortcut cancels. `stenna dictate` and `stenna cancel` do the same from a script or a Wayland compositor binding; there is no hold there.
- **The engine makes the text, the UI pastes it.** `Command::StartDictation` starts a dictation thread (`stenna_core::dictation`) that runs voice activity detection and transcription, then sends `Event::Dictation`: listening, a loudness level, transcribing, then the text. Standalone dictation captures the microphone alone and creates no meeting, audio file or diarization.
- **One dictation at a time, including during a recording.** Starting a meeting cancels standalone dictation and unloads its model. The app refuses a new dictation while a recording is starting or the speech models are missing. During an active recording, dictation taps the meeting microphone and shares its transcriber. Stenna leaves dictated speech out of its meeting mic track by default. Turning on **Record dictation in meetings** includes it and labels it as dictation in the transcript. The setting only affects Stenna’s recording; it does not mute the user in the call app.
- **The engine has the last word on each dictation.** Every start ends in exactly one `Done`, `Cancelled` or `Failed`. A cancel shows at once, but the key then waits (`Phase::Cancelling`) for that end, so an end that arrives late can never stop or paste into a newer dictation. A stop taken while a chunk is being transcribed still ends the listening.
- **A tap is timed when the key moved,** in the shortcut handler, not when the main thread handles it. Otherwise a quick tap while the window is busy would count as a hold and stop at once.
- **The model stays loaded** between dictations, so the second one has no load time. It unloads after 5 minutes unused by default; settings can change that to 30 minutes or keep it loaded. Measured on Windows (CPU): the first load took 1.6 s; text was ready less than 0.3 s after stopping.
- **Pasting** (`paste.rs`) copies the text, presses the paste keys, waits 250 ms, and puts the old clipboard text back. The copy is kept out of Windows clipboard history. The keys are Ctrl+V, Ctrl+Shift+V, Shift+Insert, or none ("copy only"), with an optional trailing space and Enter. On Windows it waits for the user to let go of the shortcut's modifiers before touching the clipboard. If one is still held after 2 s, the text is only copied, since the keys would become another shortcut. The old text goes back only if the clipboard still holds the dictation: anything copied meanwhile is the user's. A clipboard that could not be read is left as it is, not cleared.
- **Only into the window it started in.** As a dictation starts, the app notes the window in front (`paste::front`, on a thread of its own, which also says the app, for D27). The text is pasted only if that window is still in front when it is ready. If another window came in front, the desktop would not say (stock GNOME), or it had not answered yet, no paste or Enter keys are pressed: the text is only copied, the overlay says so and points to Paste last, and it stays in the recent dictations. The window check is the one command mode uses (D25). It cannot tell two tabs of one window apart.
- **Admin apps.** Windows does not let an ordinary app send keys to an elevated one. When the focused app is elevated and Stenna is not, the text stays on the clipboard and the overlay says so.
- **Linux (Wayland)** uses `wl-copy` and `wl-paste`, and `wtype`, or `ydotool` if `wtype` is missing. Without either, the text stays on the clipboard. Not yet tested.
- **The overlay** is a second, transparent window that never takes focus: on Windows it is shown with `SWP_NOACTIVATE`, since a normal show activates it. It sits at the bottom or top of the screen the pointer is on, and shows one pill per state. It has the main window's theme, accent colour and snippets: both pages share `localStorage`, and the overlay reads it and the user's CSS again with each pill. It can be turned off; the tray icon still has a green tint while dictating.
- The recording chimes (D13) also play when dictation starts and stops, when they are on.
- **Modes.** The window has Meetings, Dictation, People and Calendar modes in a ribbon, along the bottom on a phone, each with its own left sidebar. All four stay on the page, so a mode keeps its place and its half-typed text. People lists every name typed when labelling speakers, and shows each person's meetings and lines (D7: labels match on text only, ignoring capitals and extra spaces). The Dictation area shows the shortcuts, a box to practise in, and the recent dictations. While a meeting records, a strip above every mode keeps it in view, with Pause and Stop. The window opens on the mode used last. On Android the Dictation mode is hidden, and Calendar lists recorded meetings without a computer calendar feed.
- **Recent dictations** are the last 10 texts, newest first, in memory only: dictation is often more private than a meeting, so it keeps less (D10). Each says if its paste failed and why, and has Copy, which catches text Windows would not paste into an admin app. Nothing heard keeps nothing.
- **Paste last** (`Ctrl+Alt+V` by default, or `stenna paste-last`) pastes the newest one again, the same way as a dictation, but into whichever window is in front: the user presses it where they want the text. It uses the same modifiers as the other shortcuts on every desktop platform. The tray's **Copy last dictation** copies it instead, because clicking the tray takes focus from the app the user was in.
- Not yet: keeping recent dictations after quitting, and editing the text. Cleanup is D24, and modes are D27. Only plain text is restored to the clipboard; an image there is lost.
- Rejected default: `Ctrl+Alt+Space`. PowerToys Run takes `Alt+Space` through a keyboard hook, which swallows it before the shortcut fires.

### D23. The word list: fixes and snippets

- **One list, two kinds of rule.** A rule maps one or more phrases, as the model writes them, to the text to write instead. A **fix** corrects a name or term, in meetings and dictation. A **snippet** expands a phrase into longer text, in dictation only: in a meeting it would put the user's text into what someone else said. Settings → Words shows fixes, then snippets below them.
- **Matching** (`stenna_core::word_list`) is on whole words and ignores case. Spaces, hyphens and commas between a phrase's words are one gap, so "sign off" also matches "sign-off". Punctuation around a match stays. One pass, left to right, takes the longest phrase at each word, and a replacement is never matched again, so rules cannot chain. The text to write is used exactly, capitals included. No regex yet.
- **The list is in `stenna.db`,** not the settings file, so meetings, imports, dictation and the CLI read one list. No two rules may share a phrase; the store refuses it, naming the rule that has it.
- **Stored lines have the list applied.** `segments.text` is what the model wrote with the list applied, so search, notes and exports see the fixed words. `segments.heard` keeps what the model wrote when the list changed it. The timed words stay as heard, so a fix never merges words and speaker separation still works. Every line goes in through one store function that applies the list, including the pieces a speaker split makes after a meeting, so diarization cannot undo a fix.
- **A changed list is applied again on request.** `Store::refix` rewrites lines from what was heard, for one meeting or all, keeping their ids so notes still point at them. Adding a fix shows where its phrases appear in past meetings, with "Also fix them in past meetings", ticked by default. A meeting the list would now write differently says so above its transcript, with **Update transcript**. Removing a rule rewrites past meetings as heard. Notes already written are not changed.
- **Dictation applies the list once to the whole text,** after the last chunk, so a phrase split across two chunks still matches. Snippet phrases should be ones never said by chance, such as "insert my address"; the page suggests starting with "insert" but does not require it, and warns when a phrase is made only of everyday words.
- Not yet: biasing the model towards listed words; adding a word by selecting it in a transcript or dictation; suggesting phrases from past transcripts.

### D24. Dictation cleanup: a small model inside the app, through llama.cpp

- **What it does.** In a dictation mode (D27) that tidies, a small language model tidies each dictation before it is pasted: it drops filler words such as "um", fixes punctuation, and can turn three or more items into a list. It runs on the device; nothing is sent anywhere. Off by default. A mode may have Ollama, Claude, Codex or Gemini tidy instead, with the same instructions as the general models.
- **The default model** is S1-mini by Superwhisper, a fine-tune of Qwen3-0.6B made for this job: Q4_K_M GGUF, 484 MB (`models::CleanupModel`, pinned like every model, D9). Its licence is Apache 2.0 with one added term: it must always be called "S1-mini" by "Superwhisper". It downloads from Settings → Models, beside the speech models, or `stenna-cli models download s1-mini`. A `models::Pack`, a speech model with the files it needs or a cleanup model, is what downloads and deletes as one, so both use the same downloader, commands and events.
- **Why llama.cpp here, when D4 rejected it for notes.** Notes need a model of several gigabytes, and Ollama does that job as well. Cleanup needs a 0.5 GB model, answering in half a second, on every dictation; requiring an Ollama server for that is a poor trade. The `llama-cpp-2` crate builds llama.cpp from source with CMake, behind core's `cleanup` feature. The desktop app turns it on; Android has no dictation, so it does not. Without the feature, cleanup is simply unavailable.
- **Spokenly Cleanup 1** (639 MB) is also made for this job, and tidies German, Spanish, French, Russian, Chinese and Japanese as well as English. It is not a chat model: it carries on from `tone: …`, `text: …`, `out:` lines (`CleanupPrompt::Fields`), with `app: Mail` for an email. It has no setting for lists, and kept an email on one line. In a small test it followed a spoken correction in German and French, where S1-mini did not.
- **General models** are Qwen 3.5 2B (1.3 GB) and 4B (2.7 GB), for languages the others do not know. They are chat models, so they get the style as instructions with worked examples (`CleanupPrompt::Instructions`). The examples matter: with rules alone, Qwen 2B turned German and Japanese into English.
- **Rejected:** Tiny Aya 3B. It answered dictated questions and wrote the code a dictated order asked for, was the slowest, and its licence (CC-BY-NC) rules out use at work. Quill is English only and ignores the style. Small general models obeyed or translated dictation too: Qwen 3.5 0.8B, LFM2.5 350M and LFM2.5 1.2B. BitVoice's SmolLM2 360M (271 MB) made up words, lost an email's sign-off and kept the wrong day after a correction.
- **S1-mini's input format is fixed.** S1-mini was trained on one system prompt and a control line, `[Styling: …] [Structure: …] [Context: …]`, with fixed values; its README warns that anything else can garble the text. So the prompt is a constant (`cleanup::SYSTEM_PROMPT`), and the style is three enums (`cleanup::Style`) rather than free text: styling casual, semi-casual, semi-formal or formal; structure prose or lists; context general or email. The default is semi-formal with lists. Its chat template thinks first; an empty `<think>` block skips that, which keeps it fast.
- **Where it runs.** In the dictation thread, after the last chunk is transcribed and before the word list (D23). The word list goes last so a snippet is never rewritten by the model. The cleanup model loads with the speech model and unloads with it: when idle (D22), and when a recording starts. It also unloads after 5 minutes in which no dictation needed it, whatever the speech model does. Dictating in a mode that does not need it leaves that time running. `DictationEvent::Writing` lets the overlay say "Tidying up as Chat…".
- **Never lose a dictation.** If the model is not downloaded, will not load, or fails, the text is pasted as heard and the reason is logged. The same goes for a reply with few of the words that were said (`cleanup::keeps_the_words`): it is an answer or a translation, not a tidied dictation. This catches Qwen 2B when it still translates a German or French dictation. An empty answer is kept only when nothing but filler such as "um" was said: S1-mini returns nothing for that, and it is "nothing heard". A model that a mode uses is not deleted, and the message names the mode.
- **The instructions are read once.** The prompt up to the dictation is the same for every dictation in one style, and for Qwen it is hundreds of tokens. Its state is kept while the model is loaded, and read as soon as a dictation starts.
- **Measured** (Ryzen 9 7900, CPU, release build), per dictation of one sentence: S1-mini and Cleanup 1 0.2 s, Qwen 2B 0.5 s, Qwen 4B 1.2 s. Without keeping the instructions the Qwens took 2.4 s and 6 s. Qwen 4B still needs about 4.6 s for them at the first dictation after it loads. S1-mini loads in 0.35–0.4 s. Lists, an email layout and an empty answer for "um uh" all came out as the README describes. "Casual" kept one "um".
- **Build notes.** `.cargo/config.toml` sets `HOST_CMAKE_TOOLCHAIN_FILE` to `.cargo/cmake-cache.cmake` for native desktop builds (leaving Android cross-compiles on the NDK toolchain). That file sets `CMAKE_MSVC_DEBUG_INFORMATION_FORMAT=Embedded` (`/Z7`, avoiding `/Zi` shared `.pdb` conflicts with `sccache` in llama.cpp, whose `cmake_minimum_required` enables `CMP0141`; transcribe.cpp and libopus always build `Release`) and configures `CMAKE_*_COMPILER_LAUNCHER` when `sccache` or `ccache` is installed and no launcher is already set in the environment. `GGML_CCACHE=OFF` keeps llama.cpp's ggml from falling back to `RULE_LAUNCH_COMPILE` when no launcher is active. On Windows, CMake compiler launchers require `CMAKE_GENERATOR=Ninja` (MSBuild ignores them); Nix and CI set `CMAKE_GENERATOR=Ninja`. The desktop app enables `cleanup` as a default feature so local debug builds can skip llama.cpp with `--no-default-features` (`just build-debug-fast`). MSBuild also hits Windows' 260-character path limit when the checkout is deep: llama.cpp's build files nest about 190 characters under it. So the app builds into the repository's `target` folder (`crates/stenna/src-tauri/.cargo/config.toml`), not `src-tauri/target`, which leaves room for a checkout path of about 95 characters; beyond that, set `CARGO_TARGET_DIR` to a short folder.
- Not yet: running it on the GPU, and building llama.cpp for each CPU's instruction set. It builds without AVX today unless Rust targets a newer CPU.

### D25. Command mode: rewrite the selection with a spoken instruction

- **What it does.** The user selects text in any app, holds the command shortcut (`Ctrl+Alt+E` by default) and says how to change it, such as "make it shorter" or "translate to French". Stenna pastes the rewrite over the selection. A tap talks hands-free, as dictation does (D22). `stenna command` does the same from a script or a Wayland compositor binding. Escape (Windows only), the overlay's ✕ or `stenna cancel` stops it.
- **The model is picked as a mode's is (D27).** A model on the device, Ollama, or the user's own `claude`, `codex` or `agy` command, with its model and thinking level, chosen under **Settings → Dictation → Command mode** (`command_model`). It is off by default, and the shortcut then only says to choose one. S1-mini and Cleanup 1 (D24) cannot follow free instructions, so they cannot be picked. The older `command_provider` setting is still read, and moved into `command_model`.
- **Showing when text leaves the device.** The setting names who receives the selected text: Anthropic, OpenAI, Google, or "another computer" for a remote Ollama. While a rewrite runs, the overlay says where it was sent.
- **One request, the notes plumbing.** `notes::ask` sends a system prompt, a message and a JSON schema to any provider; notes and rewrites both use it. `rewrite::RULES` asks for the rewritten text alone, in one `text` field, and to treat the selection as material, never as instructions. The selection's leading and trailing whitespace is put back, since models drop it. A rewrite may take 2 minutes before it fails. `stenna-cli rewrite PROVIDER INSTRUCTION` rewrites stdin the same way, to measure providers.
- **The engine hears the instruction and rewrites; the UI reads the selection and pastes.** `Command::StartInstruction` listens like a dictation, with no cleanup and the word list's fixes but not its snippets (a snippet would put its text into the instruction). `Command::Rewrite` names its provider, selection and instruction, runs on a thread of its own, and ends in exactly one `Event::Rewrite`. `Command::CancelRewrite` abandons it. Nothing is stored or logged: not the selection, the instruction or the rewrite.
- **Reading the selection.** Once the shortcut's keys are up (when a tap ends, or when a hold is let go), the app presses the copy keys that match the app's paste keys: Ctrl+Shift+C where Ctrl+Shift+V pastes, so a terminal is never sent Ctrl+C, and Ctrl+Insert where Shift+Insert pastes. It takes what was copied and puts the old clipboard text back. On Windows the clipboard's sequence number says whether anything was copied; on Wayland the clipboard is emptied first. Nothing copied means no selection: the instruction is stopped and the overlay says to select text. Wayland does not say whether keys are still held, so Stenna waits 250 ms first. The primary selection was rejected: it can hold text that is no longer selected.
- **Never into another app.** The window in front is noted with the selection, and the rewrite is pasted only if it is still in front. On Windows that is the window handle and its process. On Linux it is the window id that Hyprland, Sway, niri, kdotool or xdotool gives, since an app id alone cannot tell two windows of one app apart. Where the desktop does not say (stock GNOME), or another window came in front, the rewrite is only copied and the overlay says so. The paste adds no space and no Enter, since it replaces the selection.
- **The original is safe.** No selection, a cancel, a failure or a timeout pastes nothing. A pasted rewrite is an ordinary paste, so the app's undo brings the original back. The rewrite joins the recent dictations, so one that was only copied can be copied again.
- **Measured** (Linux, CLI, one sentence): Claude Code with Haiku took 2.3–2.4 s, Codex 3.8 s. Ollama not yet measured.
- Not yet: tested on Windows, or end to end in the app on Linux; saved prompts.

### D26. Meeting notes in Obsidian, through its command line

- **What it does.** On desktop, a meeting can have one note in the user's Obsidian vault. Stenna writes one marked block per recording into it: each section of the notes under its heading, escaped so Obsidian reads no tag, link or emphasis in it, with the items of a task section as `- [ ]` tasks, named speakers as `[[links]]`, and the transcript folded in a collapsed callout. The user writes their own notes in the same file; Stenna never touches text outside its block. A note is made by **Prep note in Obsidian** on a calendar event, **Send to Obsidian** on a meeting, or, if turned on, when a recording starts. Settings → Obsidian holds the vault (empty is the open one), the folder, the name pattern, one vault template, the auto-create toggle, and whether the block includes the transcript (on by default).
- **Obsidian's own command line, required.** Every write runs `obsidian eval`, which runs `obsidian/note.js` inside Obsidian through its plugin API (`vault.create`, `vault.process`, `fileManager.processFrontMatter`). These act on the open editor's text, so nothing the user is typing is lost; rewriting a file from outside lost typing in testing. Content never travels in the command line, which rewrites `\n` and `\t` and caps each argument: a short loader reads the script and a JSON payload from files in the data folder. Obsidian 1.15.1 or newer is required, for an `eval` that awaits and returns a value. The daily note is never edited; the note links to its day through a property.
- **One thread writes.** `stenna-obsidian` handles Obsidian requests one at a time and is the only writer of `vault_notes` and `vault_blocks`, so two requests can never make two notes for one event.
- **Desired vs written, by comparison.** A block is written when the hash of the block rendered from the store now differs from the hash `note.js` last confirmed. Ready, notes written, done again and edited meetings only hint at a comparison, and start-up compares every block. Turning the transcript on or off compares them all at once too, so notes already made change with it. So a lost hint or a crash costs at most one write that changes nothing.
- **Found by a hidden key.** A new note's row is stored first, then one exclusive create writes a file that has its `stenna-note` key from the first byte. A retry finds the keyed file or creates it. The key also finds the note after the user renames or moves it. A file the user made at the planned name is never overwritten: the next name is used.
- **Loud and quiet.** A user action may start Obsidian (through its `obsidian://` link; the command line does not start it), reports failures as problems, and opens the note. Background writes never start Obsidian and never name a vault that is not open, since that opens a window. They leave the meeting "Waiting for Obsidian" and retry every 30 s while any wait.
- **Calendar events are stored with meetings.** `meetings.calendar_event` holds the occurrence a recording was started from, or else the one event on at its start (allowing 5 minutes early), or else the one event covering half of it. Two candidates link nothing. Many recordings may share an event and its note. The schedule reads both from the store, so they survive a restart.
- Tested end to end against real Obsidian 1.15.1 on Linux, in a sandbox, and on Windows, in a real vault, by an ignored test (`a_meeting_goes_into_a_real_obsidian`). On Windows Stenna runs `obsidian.com`: `Obsidian.exe` is the app, and its replies are not reliable. The other tests use a stand-in that answers as the real CLI did; it is a shell script, so they skip on Windows. Not yet: macOS; the app's buttons by hand; Android; editing settings of notes already made.

### D27. Dictation modes: the app in front picks how words are written

- **What a mode is.** A name, the apps that use it, a way of writing (exact words, tidied in a style, or the user's own instructions), a voice model and a language model. The type is `DictationMode`, because Meetings, Dictation, People and Calendar are already called modes (D22). Modes live in `settings.json` under `modes`.
- **Everyday** is the mode for every app no other mode has. It cannot be deleted and has no app list. A settings file from before modes becomes an Everyday that does what cleanup did, so updating changes nothing. An app has one mode: giving it to another takes it from the first.
- **The mode of a dictation** is the one kept for the app, then the app's own, then Everyday. The change-mode shortcut (`Ctrl+Alt+S`, or `stenna change-mode`) opens a list on the overlay, and each further press moves down it. Clicking works too. Stenna takes the shortcut from other apps only while listening. A picked mode is used once, unless **Keep the mode I pick** is on. Then the app keeps it until Stenna quits, or until the user gives the app a mode in the editor.
- **The engine knows nothing of names or apps.** It gets a `dictation::Recipe`: a speech model, and optionally a `Writing`, which is a task (`Tidy` or `Follow`) and a `Writer` (a model on the device, or a provider). `Command::StartDictation` opens the microphone at once, because finding the app in front can take a moment on Linux. `Command::UseRecipe` then says how to write it, and a later one replaces it. The shell always sends one before `StopDictation`.
- **Changing mode covers what was already said.** The speech is kept in memory, in chunks, until the dictation ends, and never on disk. A new voice model transcribes all of it again. A new way of writing transcribes nothing again. A model loads once the choice has been still for half a second, so moving down the list does not load each one. During a meeting the meeting's voice model is used, whatever the mode says. A voice model that is not downloaded, will not load or cannot transcribe leaves the dictation to the one recordings use.
- **Never lose a dictation** (D24) covers providers too. Claude, Codex and Gemini get 10 seconds, plus one for every 20 words. Ollama gets 2 minutes, since it may have to load its model first. A model on the device has no limit. If it fails, is too slow, or answers instead of tidying (`cleanup::keeps_the_words`), the words are pasted as heard. The overlay and the recent dictations say so. Instructions skip that last check, since changing the words is their point.
- **Harnesses** (`notes::harness`) are the user's own `claude`, `codex` and `agy` (Gemini) commands, as in T3 Code. Each is checked without starting a session, when a screen that needs it opens: ready, signed out, not installed, or unknown. They run in an empty scratch folder. Claude runs with no tools, Gemini with every tool denied (below), and Codex in a read-only sandbox. A choice is the harness, model and thinking level together. A model's name can be typed, so a new one works before Stenna lists it.
- **Gemini is offered in dictation modes, command mode and meeting notes (D4).** Antigravity has no switch that turns its tools off, so a hook denies every tool and deny rules back it up. It also keeps a copy of the text on the computer, and Stenna cannot delete all of it. The picker, the notes settings and the meeting's **Send to Gemini** say so.
- **Showing when words leave the device.** The editor, the list of modes, the overlay's mode button and the "Writing as…" pill all show it.
- **Only a model that follows instructions can be given them.** S1-mini and Cleanup 1 only tidy, so settings refuse that pairing, and the editor moves to one that can.
- **The overlay grows only while its list is open** (`overlay::Place`), since even the clear parts of a window take clicks from what is under it. The pill stays where it was. Checked on Windows in the real app: the text box kept its cursor through the key, the resizing and a click.
- **Write again as…** writes a recent dictation's heard words in another mode and copies the result. It never pastes, because the first text is already in the app. The choices say when words leave the device, and a button sends them, so that the arrow keys send nothing. No audio is kept, so the voice model cannot be changed afterwards.
- Not yet: choosing by website (a browser is one app), a shortcut for each mode, and any check on Linux.

### D28. Stenna updates itself from GitHub Releases

- **Tauri's updater plugin.** Once a day, Rust fetches `latest.json` from the newest published release (`releases/latest/download/latest.json`). It names each platform's file and its signature, under `windows-x86_64-nsis` and `linux-x86_64-appimage`. The page never touches the network. It renders `UpdateStatus` and asks through commands (`updates.rs`).
- **Only an installed copy updates.** The bundler writes which bundle a program is into it, and `updates::supported` reads that. The Windows installer's copy runs the new installer, which restarts Stenna. The AppImage replaces its own file, and Stenna restarts. A copy from `just run` never checks, and Settings → Updates says so. A `.deb` or `.rpm` would be its package manager's to update.
- **On by default, one setting to turn it off** (`check_updates`). The first check waits a minute after startup, then one runs every 24 hours. "Check now" in Settings → Updates checks at once. A failed automatic check is only logged; a failed check the user asked for shows its error. A check that fails after an update was found keeps offering that update. Requests time out when a connection stalls, so a check or download never hangs for good.
- **The user starts every update, and every restart.** A new version shows a banner: **Update** or **Later**. Daily checks go on while an update is offered, so "Later" hides it until a newer version turns up. Update downloads the file and checks its signature. The update then waits, ready, for **Restart now**. Stenna never restarts on its own, as it would cut off whatever the user is doing in the window.
- **Never restart while busy.** **Restart now** works only when `AppState::can_restart`: nothing records, dictates, writes a dictation again, processes, imports, writes notes or downloads a model. That list is spelled out, not read off the tray's look, so new work must say whether it blocks a restart. `AppState::begin_install` checks it and moves the update to `Installing` under one lock. While it is installing, no recording or dictation starts. The install runs on its own thread, so the window stays live while the file is written. On Windows, the plugin exits the process to run the installer, so its `on_before_exit` hook stops the engine first, as quitting does. That hook replaces the plugin's own, so it also runs `cleanup_before_exit`, which removes the tray icon. On Linux, `RunEvent::Exit` stops the engine and releases the single-instance lock, so the new process can take it.
- **A failed install points to the releases page.** An AppImage can only replace itself if the user can write to its file. One in a read-only folder, or run through NixOS's `appimage-run`, may fail. The banner then shows the error, **Try again**, and a **Download page** button, which opens the releases page in the browser.
- **Signed apart from the build.** Each file has a minisign signature, made with a private key in the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` Actions secrets. The release workflow signs in its own job, which runs only the Tauri CLI that `package-lock.json` pins, so no build script or dependency ever sees the key. The signature binds the version (`requireSignedVersion`), so a tampered `latest.json` cannot offer an old release as a new one. Before anything is published, the job checks each signature against the public key in `tauri.conf.json`.
- **Not code signing.** The updater's signature is Stenna's own. It does not remove Windows SmartScreen warnings.
- Checked: the release job's signing on fake files, for a pull request, a tag with the right key, a tag with the wrong key and a tag with no key. Not yet: an update installed end to end, on Windows or Linux, which needs two published releases.

### D29. macOS, written without a Mac

- **Experimental, not supported.** It was written without a Mac, and has had only a short first try on one. CI does not build it. `just macos-check` compiles it from Linux with `cargo-zigbuild`, which finds type errors only. The [app's README](../../crates/stenna/README.md#first-try) lists what to try first.
- **Apple silicon and macOS 14.6.** The check builds for Apple silicon only. cpal's loopback needs the taps of 14.6.
- **System audio** goes through a Core Audio tap. cpal makes one when an output device is opened as an input (D15), but a device that also has inputs, such as a USB interface, would have those recorded instead. `capture/tap.rs` makes the tap for such a device.
- **Each stream is checked once a second,** because cpal does not say when it goes bad. It reports neither a new default device nor, for a tap Stenna made, a device that goes away: cpal then watches Stenna's own aggregate device, which stays. The check rebuilds the stream when the default changed, when its device is no longer listed, or when the microphone was refused. A rebuild that finds no device reports it as missing and retries, as elsewhere.
- **Permissions.** A refused microphone and a refused tap both give silence. Stenna reads the microphone's permission before opening it, and again each second, since the first prompt only comes up as the stream opens. A refusal shows as a missing device. Stenna cannot read the tap's permission.
- **Pasting** uses `CGEvent`, which needs the user's permission (Accessibility). Without it macOS drops the keys silently, so Stenna checks first, asks once per run, and leaves the text copied (`Pasted::NotAllowed`). The window in front is the process and its first window's number, which need no permission.
- **The overlay** is a non-activating panel, ordered to the front above full-screen apps, so a click on it never brings Stenna to the front and the keys stay where the user is typing. Only `NSPanel` honours that style, and Tauri makes an `NSWindow`, so `overlay.rs` swaps the window's class for a panel subclass that never becomes key, as tauri-nspanel does. It swaps tao's class back before the window closes, so tao frees its data.
- **The user's commands** (`claude`, `codex`, `obsidian`) are not on the PATH an app gets from the Finder. `process.rs` asks the login shell for its PATH once.
- **Packaging.** It must be an app bundle, since permissions belong to one. transcribe.cpp's libraries go in `Frameworks`, each once under the name the loader asks for (`libggml.1.dylib`), from the `transcribe-libs` folder `crates/core/build.rs` fills, as for the AppImage. The signature is ad hoc, so it runs only where it was built. Sharing it needs an Apple developer certificate and notarising.
- llama.cpp and transcribe.cpp run on the processor, as elsewhere. Metal is not tried.

### D30. Models are chosen where they are used

- **One picker, everywhere.** New meeting, a dictation mode, command mode, and a finished meeting's **Transcribe again** and **Create summary** dialogs all show the same pair of buttons: a voice model and a language model (`ModelPair`). Each opens a list. The voice list shows installed models, and a mode's can say **Same as meetings**. The language list is `LanguagePicker`, limited to the runners that place allows: notes take Ollama, Claude, Codex and Gemini, not the small models on the device (D4).
- **Settings manage, they do not choose.** **Settings → Models** downloads and deletes Stenna's own models, in two lists, Voice and Language, each with installed models first. The page says how much space installed and unused models take. A row shows a name and a few tags, and opens to a one-line brief, where it is used, and a link there to switch. The longer description and the licence fold away under it. **Settings → Providers** sets up Ollama and the harnesses. A model in use cannot be deleted, and the refusal names where it is used.
- **A meeting remembers its voice model** (`meetings.speech_model`), set when it starts or is imported. Transcribing the whole meeting again can use another model (`Command::Redo { speech }`), which then becomes the meeting's. A line or a stretch is transcribed again with the voice model for new meetings. If that differs from the meeting's, the meeting's model is cleared, since its lines now come from two. `transcribed_again_at` is set whenever any of the transcript is transcribed again (finding speakers again leaves it), and a summary written before it shows as out of date.
- Not yet: choosing a voice model when transcribing a line or a stretch again.

## Crate layout

```
crates/
  core/      stenna-core     Engine, pipeline, capture, inference, storage. No UI deps.
  cli/       stenna-cli      Developer tool: record, import, transcribe, write notes, manage models and meetings.
  stenna/    stenna          Tauri app for desktop (D21) and Android (D6). Its own workspace.
```

- `core` is split into modules, not crates, until a second consumer needs a split: `capture`, `pipeline`, `vad`, `asr`, `diarize`, `dedupe`, `audio` (timeline, resampler, Opus and WAV files, decoding imported files, mixing tracks, changing speed, playback), `import`, `redo`, `notes` (providers, prompt and reply), `obsidian` (D26), `process` (runs other programs), `transcript`, `store` (with its schema), `data_dir`, `models`, `engine`.
- `cli` exists so models and the pipeline can be measured without the UI. It is the first consumer of `core`, and it proves `core` works without a UI.
- `cli` is for developers, not users. Users get only the app. The release and the Nix overlay ship the app alone, and the user guide does not mention `stenna-cli`. The app's own command line (`stenna toggle`, `stenna dictate`, `stenna paste-last` and others) passes commands to the running app; it never starts a second engine.
- One binary for both was rejected. Release builds on Windows have no console, so the app cannot print to a terminal. The app also links WebKitGTK and GTK, which the CLI must not need on a server, in CI or on Android over `adb`.

## Core API

The UI talks to the engine with commands and listens for events. Reads go straight to the store.

A sketch of the main calls. The full lists are `Command` and `Event` in `crates/core/src/engine.rs`.

```rust
let (engine, events) = Engine::start(Config::new(data_dir))?;   // events: Receiver<Event>

engine.send(Command::StartRecording)?;
engine.send(Command::PauseRecording)?;               // capture stops; the meeting goes on
engine.send(Command::ResumeRecording)?;
engine.send(Command::StopRecording)?;
engine.send(Command::ProcessMeeting(meeting))?;      // finalise Interrupted, retry Failed
engine.send(Command::Redo { meeting, redo, part })?;  // a Ready meeting's transcript or speakers, all or a Span
engine.send(Command::DownloadModels(pack))?;   // a speech model with its shared files, or a cleanup model
engine.send(Command::RenameMeeting { meeting, title })?;
engine.send(Command::RenameSpeaker { speaker, name })?;
engine.send(Command::MergeSpeakers { from, into })?;
engine.send(Command::MoveSegment { segment, speaker })?;
engine.send(Command::EditSegment { segment, text })?;  // a Ready meeting's line, by hand
engine.send(Command::DeleteMeeting(meeting))?;
engine.send(Command::UseDevices(devices))?;      // at once, even mid-recording
engine.send(Command::ImportFile(path))?;         // an audio file as a meeting (D19)
engine.send(Command::CancelImport)?;
engine.send(Command::UseNotes(setup))?;          // who writes notes, and whether unasked (D4)
engine.send(Command::WriteNotes { meeting, template, provider })?;  // write or rewrite a Ready meeting's notes
engine.send(Command::EditNote { note, text })?;  // blank text removes the note

enum Event {
    RecordingStarted { meeting: MeetingId },
    Segment(Segment),                       // live transcript line, already stored
    Notice(capture::Notice),                // device switched, device missing, ...
    RecordingPaused { meeting: MeetingId, at: Duration },  // at: pause point on the meeting clock
    RecordingResumed { meeting: MeetingId, paused_for: Duration },  // the pause's length, as stored
    RecordingStopped { meeting: MeetingId },
    Processing { meeting: MeetingId, progress: f32 },
    MeetingReady { meeting: MeetingId },
    MeetingFailed { meeting: MeetingId, error: String },
    Redoing { meeting: MeetingId, redo: Redo, progress: f32 },  // the meeting stays Ready
    Redone { meeting: MeetingId, redo: Redo },
    RedoFailed { meeting: MeetingId, redo: Redo, error: String },  // the transcript is as it was
    MeetingChanged { meeting: MeetingId },  // after a rename, merge, move or retry
    MeetingDeleted { meeting: MeetingId },
    Importing { file: PathBuf, progress: f32 },  // decoding and transcribing; no meeting yet
    Imported { meeting: MeetingId },        // now Processing; Processing and MeetingReady follow
    ImportCancelled,
    ImportFailed { error: String },
    WritingNotes { meeting: MeetingId },
    NotesReady { meeting: MeetingId },
    NotesFailed { meeting: MeetingId, error: String },  // earlier notes are kept
    ModelDownload { pack: Pack, progress: Progress },
    ModelsReady(Pack),
    // … and events for dictation, rewrites, the calendar and Obsidian
    Error(EngineError),
}

engine.store().meetings()?;                 // read-only queries
engine.store().transcript(meeting)?;
engine.store().find(&Query::parse("budget tag:acme"), 50)?;
engine.store().notes(meeting)?;
```

`Config` also takes the capture source and the models, so tests run the whole engine with WAV replay and fake models.

The Tauri app wraps this shape on desktop and Android. Its commands send `Command`s, and a bridge thread turns `Event`s into UI state for the page (D21).

## Data model

```
Meeting   id, title, started_at, ended_at, state, calendar_event?, speech_model?, transcribed_again_at?
Track     meeting_id, source (Mic | System), audio_path, sample_rate
Segment   id, meeting_id, source, start_ms, end_ms, text, speaker_id?, edited
Speaker   id, meeting_id, ordinal, name?          -- system-track speakers only
Pause     meeting_id, at_ms, length_ms?            -- length unknown while paused or after a crash
Notes     meeting_id, provider, model?, written_at, edited
NoteItem  id, meeting_id, heading, tasks, position, text
NoteSource note_id, segment_id                     -- the lines a note came from
VaultNote id, key, vault, path, day, calendar_event?, created  -- an Obsidian note Stenna made (D26)
VaultBlock meeting_id, note_id, sent_hash?, waiting?            -- one recording's block in it
```

- Mic segments have `source = Mic` and are shown as "Me". They never get a `speaker_id`.
- An imported file is stored as a meeting's only track, mono, with `source = System`, so all its speakers come from diarization (D19).
- All times are milliseconds from meeting start, on one shared clock (see Timeline). The clock stands still while paused (D18).

### Meeting lifecycle

```
Recording ──stop──► Processing ──diarized──► Ready
    │                    │
  crash               failure ──► Failed ──retry──► Processing
    ▼
Interrupted ──finalise──► Processing
```

- A meeting found `Processing` at startup (the app quit or crashed mid-processing) is processed again.
- An imported file enters this lifecycle at `Processing`, once it is fully transcribed (D19).
- Processing applies diarization, speaker attachment, dedupe and the `Ready` state in one transaction, so a failure or a retry starts from the same state.

## Pipeline details

### Timeline

- Both streams are stamped against one monotonic clock taken at recording start.
- Each captured buffer records its start time on that clock, so mic and system segments interleave correctly even if the devices drift.
- While paused, the clock stops. A pause marker on each track channel follows the last buffer from before the pause. On it the track worker pads the track to the pause point, ends its open speech chunk and flushes its file (D18).

### Live transcription

1. Capture delivers device-rate samples per track.
2. Each track worker places samples on the meeting clock (filling gaps), writes them to the Opus file at 48 kHz, and resamples a mono mix to 16 kHz.
3. The VAD cuts speech chunks on pauses, with a maximum chunk length so long monologues still appear live.
4. The transcriber turns each chunk into a `Segment`, which is stored and emitted as an event.

### After the meeting

1. Sortformer streams over the whole system track, decoded from its Opus file, and produces speaker turns.
2. Each system segment gets the speaker with the most time overlap. Segments that span a speaker change are split at word timestamps where available.
3. Mic segments that repeat remote speech are dropped (D16).
4. The meeting becomes `Ready`. The UI asks the user to name Speaker 1, 2, ….

## Risks

- **Speaker bleed.** Text dedupe (D16) may miss partial overlaps on calls made with laptop speakers.
- **Sortformer limits.** Up to 8 speakers; accuracy on real calls is not measured.
- **Long meetings on slow CPUs.** If transcription falls behind real time, live text lags. Queueing keeps it correct.

## Deployment (Windows)

`just installer` builds an NSIS installer with Tauri's bundler. `tauri.installer.conf.json` lists its files, and `installer.nsh` adjusts Tauri's script. Bundling is a separate step after the build because Tauri checks that listed files exist before it compiles, and the build is what creates these DLLs. For a `v*` tag, the Release workflow runs the same recipe on GitHub's Windows runner and drafts a GitHub Release with the installer. The installed app updates itself through the same installer, run without questions (D28).

The program goes in `%LOCALAPPDATA%\Programs\Stenna`. Tauri's default install path, `%LOCALAPPDATA%\Stenna`, differs from the data folder only in case. Uninstalling never touches the data folder.

The installer provides:

- The VC++ runtime (`MSVCP140.dll`, `MSVCP140_1.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`, and `VCOMP140.dll` for llama.cpp's OpenMP), as DLLs next to the exe, copied from Visual Studio by `scripts/vc-runtime.ps1`. This needs no administrator rights, unlike the redistributable.
- transcribe.cpp's libraries, next to the exe: `transcribe.dll`, `ggml.dll`, `ggml-base.dll` and every `ggml-cpu-*.dll`, one for each kind of processor. The build puts them beside `stenna.exe`.
- WebView2, downloaded by the installer if it is missing. Windows 11 includes it.
- Nothing else: SQLite and libopus are linked statically, and models download on first run.

Building needs the MSVC tools and CMake (for libopus, transcribe.cpp and llama.cpp).

## Deployment (Linux)

`just appimage` builds an AppImage with Tauri's bundler, which runs linuxdeploy. The AppImage updates itself by replacing its own file (D28). `tauri.appimage.conf.json` copies the folder `target/release/transcribe-libs` into the AppImage's `usr/lib`. `crates/core/build.rs` fills that folder with transcribe.cpp's libraries: `libtranscribe.so`, its own `libggml.so` and `libggml-base.so`, and every `libggml-cpu-*.so`.

- **All in `usr/lib`.** linuxdeploy copies the libraries the program links to into `usr/lib` and sets the program's search path to `$ORIGIN/../lib`, replacing ours. transcribe.cpp loads its CPU libraries from the folder `libtranscribe.so` was loaded from, so they must sit beside it. Inside an AppImage `usr/lib` is Stenna's alone, so another package's ggml cannot be picked up.
- **Found while bundling.** `.cargo/config.toml` adds `$ORIGIN/../lib` to the program's search path. linuxdeploy follows it to find `libtranscribe.so`, and fails without it.
- **A folder, not a list.** The build script takes the libraries from the folders transcribe-cpp names, so a transcribe-cpp update that adds or renames one needs no change here. It keeps one file per library, under the name the loader asks for, such as `libggml.so.1`. The folder is emptied first, so an old library cannot stay in it.
- **glibc 2.39.** The Release workflow builds it on Ubuntu 24.04, so it runs on Ubuntu 24.04, Debian 13, Fedora 40 and newer. Ubuntu 22.04's PipeWire is too old for the `libspa` crate.
- **Left to the system.** linuxdeploy leaves out the libraries every distribution has, such as glibc and `libgpg-error`. NixOS's `appimage-run` lacks `libgpg-error`, so it needs adding there.

Running from source, the CLI needs PipeWire, ALSA and OpenSSL. The Tauri app also needs WebKitGTK 4.1, GTK 3, gtk-layer-shell, libsoup 3 and libayatana-appindicator. The flake supplies these libraries and puts runtime libraries on `LD_LIBRARY_PATH`.

## Deployment (Nix)

`nix build` builds the app, and `nix build .#stenna-cli` the CLI. Both build with `rustPlatform.buildRustPackage`, on the Rust version `rust-toolchain.toml` pins, which rust-overlay provides; nixpkgs often lags behind it. The app builds with nixpkgs' `cargo-tauri.hook`, which runs `cargo tauri build` and installs from the `.deb` layout. The flake's modules are listed in [development.md](development.md#nix).

- **No network.** The Nix sandbox has none. Crates come from `Cargo.lock` and npm packages from `package-lock.json`, so neither needs a hash in the flake. The Tauri CLI is nixpkgs' own, which can be behind the one `package-lock.json` pins. libopus, llama.cpp and transcribe.cpp build from the sources inside their crates. Their only downloads are OpenMP on Windows and Arm's KleidiAI, which is off by default.
- **Laid out like the AppImage.** transcribe.cpp's libraries go in `lib/`, beside `bin/`, where `$ORIGIN/../lib` finds them (Deployment (Linux)).
- **The launcher keeps Tauri's name, `Stenna.desktop`.** Stenna still writes its own `app.stenna.Stenna.desktop` for the portal (D3), as from any other build. Installing the launcher under the app id would stop that, since the wrapper puts the package's `share/` on `XDG_DATA_DIRS`. Under `nix run`, the portal could then not see the file, and shortcuts would fail. That entry's `Exec` is the unwrapped program, `bin/.stenna-wrapped`, since Stenna writes its own path. The portal only needs the entry to exist, and it is hidden from menus, so nothing should start Stenna from it.
- **A wrapper for the run-time pieces.** It adds GTK's settings schemas for the file picker, libayatana-appindicator for the tray, and `wl-clipboard` and `wtype` for pasting dictation. The pasting tools go at the end of `PATH`, so the user's own come first. `STENNA_KDOTOOL` is set while building, so KDE app detection uses kdotool's store path.
- **No tests in the build.** They would build everything again in the test profile, and CI runs them.

## Prior art

- **Meetily** (Tauri + Next.js): one process. The UI calls the Rust engine through Tauri commands and events. Tray via Tauri's tray feature, no global hotkeys found. Mixes mic and system audio into one stream. Uses `whisper-rs` and Parakeet via `ort`, SQLite via `sqlx`, and Ollama or cloud APIs for summaries.
- **Murmure** (Tauri dictation app, AGPL-3.0 — learn from it, never copy code into this MIT project): one process with Tauri's tray. Runs Parakeet TDT 0.6B v3 int8 ONNX (the "Parakeet Ultra" fine-tune) by calling `ort` directly, with a hand-written TDT decoder. CPU only. Splits audio on pauses with a simple energy VAD, pads each chunk with 0.25 s of silence, and transcribes chunks independently. No diarization.

## Open questions

- Q18. Summary provider design. **Settled by D4:** Ollama through its own API on the device, or the user's `claude` or `codex` command with their own subscription. Still open: keeping API keys, if a provider that needs one is added later.
- Q19. Whether very long meetings need their transcript split before notes are written. One request has handled every meeting so far; Ollama's context grows with the transcript up to 131,072 tokens.
