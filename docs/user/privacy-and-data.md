# Privacy and your data

Monday keeps everything on your computer by default.

## What leaves your computer

By default, two things. Neither sends data about you:

- **Model downloads.**
- **Checking for updates.** Once a day, Monday asks GitHub whether a new version is out. GitHub sees your IP address, as for any website. Turn it off in **Settings → Updates**. See [Updates](install.md#updates).

These features and settings can send data over the network:

- **Claude, Codex or Gemini.** If you choose one, your text goes to Anthropic, OpenAI or Google, through your own account. See [Providers](providers.md) for which features can use each one.
- **Gemini's copy.** Gemini also keeps a copy of each text on your computer. Monday cannot delete all of it.
- **Ollama on another computer.** Your text goes to that computer.
- **Ollama cloud models.** Even through Ollama on your own computer, a cloud model sends your text to Ollama's servers. Use a local model to keep it on your computer.
- **A calendar subscription link.** Monday fetches the link over HTTPS.

Monday warns you when your text goes to Claude, Codex, Gemini or Ollama on another computer:

- Settings name the company that gets your text.
- A meeting's button says where its transcript goes, such as **Send to Claude**.
- The dictation overlay says when a mode sends your words away. If you turn the overlay off, check the mode in **Settings → Dictation** instead.

Monday never sends a meeting to these providers without a click.

**Ollama cloud models are the exception.** Monday cannot tell a cloud model on your own Ollama from a local one. With a cloud model, your text goes to Ollama's servers with no warning:

- Meeting notes, including **Write notes automatically**, which sends without a click.
- Dictation modes and command mode.

Use a local Ollama model if your text must stay on your computer.

## Where your data lives

Everything is in one folder:

- Windows: `%LOCALAPPDATA%\monday`
- macOS: `~/Library/Application Support/monday`
- Linux: `~/.local/share/monday`, or `monday` inside `$XDG_DATA_HOME` if you set it.

Windows usually treats `Monday` and `monday` as the same folder, so no move is needed.

If your system treats them as separate folders, quit Monday and rename the old `Monday` folder to `monday` before opening the updated app. If both folders exist, keep both until you know which data you want to use.

Inside it:

- `monday.db`: meetings, transcripts, speakers, notes and tags.
- `audio/`: the recorded tracks, one folder per meeting.
- `models/`: the downloaded models.
- `settings.json`: your settings.
- `note-templates/`: your edited and own note templates.
- `themes/` and `snippets/`: your own themes and CSS snippets.
- `logs/`: log files, useful when reporting a problem. They can contain file paths, so read them before you share them.

On Android, everything is in the app's private storage.

## What Monday keeps

- **Audio** is kept, compressed, so you can listen back and transcribe again. About 15 MB per hour for each track.
- **Speaker names** belong to one meeting. Monday never stores voice prints.
- **Dictation** audio is not saved. Your last 10 dictations are kept in memory until Monday quits.
- **Dictation during a meeting** is left out of the recording by default. If you turn on **Record dictation in meetings**, it is kept in the meeting's recording and transcript.

## Export and import settings

On desktop, open **Settings → Storage** to export or import a JSON backup of your settings.

- Choose which parts to include when exporting: **Settings** (preferences, appearance and reading), **Dictation modes**, and **Word list**.
- Calendar subscription links, local export and calendar file paths, and credentials in an Ollama URL are never included in exports.
- When importing, pick which parts of the file to apply. For dictation modes and the word list, choose **Merge** to keep your existing items and add new ones, or **Replace** to swap them out.
- You can also export or import your word list directly in **Settings → Words**, and your dictation modes on the **Dictation** page.

## Delete your data

- Delete a meeting from its menu. This removes its transcript, notes and audio.
- Delete models you no longer use in **Settings → Models**.
- To remove everything, quit Monday and delete the data folder.
- Copies outside the data folder stay. These include files you saved or exported, and notes in your Obsidian vault. Delete them yourself if you want them gone.
