# Privacy and your data

Monday keeps everything on your computer by default.

## What leaves your computer

By default, only one thing: the model downloads. They send no data about you.

Other network use happens only when you choose it:

- **Claude, Codex or Gemini** for meeting notes (Claude and Codex only), dictation modes or command mode. The transcript, your words or the selected text go to Anthropic, OpenAI or Google, through your own account. Gemini also keeps a copy on your computer that Monday cannot delete. See [Providers](providers.md).
- **Ollama on another computer.** Your text goes to that computer.
- **A calendar subscription link.** Monday fetches the link over HTTPS.

Monday tells you each time words would leave your computer. It never sends a meeting away without a click.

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
- **Dictation** audio is never saved. Your last 10 dictations are kept in memory until Monday quits.

## Delete your data

- Delete a meeting from its menu. This removes its transcript, notes and audio.
- Delete models you no longer use in **Settings → Models**.
- To remove everything, quit Monday and delete the data folder.
