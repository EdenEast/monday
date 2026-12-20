# Privacy and your data

Monday keeps everything on your computer by default.

## What leaves your computer

By default, only one thing: the model downloads. They send no data about you.

Other network use happens only when you choose it:

- **Claude, Codex or Gemini.** If you choose one, your text goes to Anthropic, OpenAI or Google, through your own account. See [Providers](providers.md) for which features can use each one.
- **Gemini's copy.** Gemini also keeps a copy of each text on your computer. Monday cannot delete all of it.
- **Ollama on another computer.** Your text goes to that computer.
- **Ollama cloud models.** Even through Ollama on your own computer, a cloud model sends your text to Ollama's servers. Use a local model to keep it on your computer.
- **A calendar subscription link.** Monday fetches the link over HTTPS.

Monday tells you when words would leave your computer:

- Settings name the company that gets your text.
- A meeting's button names where its transcript goes, for Claude, Codex and Ollama on another computer.
- The dictation overlay says when a mode sends your words away. If you turn the overlay off, check the mode in **Settings → Dictation** instead.

Monday never sends a meeting to Claude, Codex or Ollama on another computer without a click.

The one exception is an Ollama cloud model on Ollama on your own computer. Monday cannot tell it apart from a local model. It shows no warning, and **Write notes automatically** can send each transcript to Ollama's servers without a click.

## Where your data lives

Everything is in one folder:

- Windows: `%LOCALAPPDATA%\Monday`
- Linux: `~/.local/share/Monday`

Inside it:

- `monday.db`: meetings, transcripts, speakers, notes and tags.
- `audio/`: the recorded tracks, one folder per meeting.
- `models/`: the downloaded models.
- `settings.json`: your settings.
- `note-templates/`: your edited and own note templates.
- `themes/` and `snippets/`: your own themes and CSS snippets.
- `logs/`: log files, useful when reporting a problem.

On Android, everything is in the app's private storage.

## What Monday keeps

- **Audio** is kept, compressed, so you can listen back and transcribe again. About 15 MB per hour for each track.
- **Speaker names** belong to one meeting. Monday never stores voice prints.
- **Dictation** audio is not saved. Your last 10 dictations are kept in memory until Monday quits.
- **Dictation during a meeting** is left out of the recording by default. If you turn on **Record dictation in meetings**, it is kept in the meeting's recording and transcript.

## Delete your data

- Delete a meeting from its menu. This removes its transcript, notes and audio.
- Delete models you no longer use in **Settings → Models**.
- To remove everything, quit Monday and delete the data folder.
- Copies outside the data folder stay. These include files you saved or exported, and notes in your Obsidian vault. Delete them yourself if you want them gone.
