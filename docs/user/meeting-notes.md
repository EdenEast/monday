# Meeting notes

Monday can write notes from a meeting's transcript: a summary, decisions and action items. Each item links back to the lines it came from.

Notes are off until you choose who writes them.

## Choose who writes notes

Pick a provider in **Settings → Meeting notes**.

- **Ollama** runs a language model on your computer. Install [Ollama](https://ollama.com) and pull a model first. Nothing leaves your computer.
- **Claude** uses your installed Claude Code (`claude`) and your own subscription.
- **Codex** uses your installed Codex (`codex`) and your own subscription.

Claude and Codex send the transcript to Anthropic or OpenAI. Monday tells you before it does, and the button on the meeting names where it goes. Monday never holds an API key.

Set up each provider in **Settings → Providers**. See [Providers](providers.md).

Gemini is not offered for meeting notes yet. It is available in [dictation modes](dictation.md#modes).

## Write notes

1. Open a finished meeting.
2. Choose **Write notes** in its notes panel. With Claude or Codex, the button says **Send to Claude** or **Send to Codex**.

Each item can be edited in place. Writing notes again replaces them, and Monday asks first if you edited them.

With Ollama on your own computer, Monday can also write notes as soon as each meeting is ready. Turn this on with **Write notes automatically**. It never sends a transcript away without a click.

## Templates

A template is the prompt the model gets. Monday comes with five: General, 1:1, Standup, Interview and Client call.

- Edit them, or add your own, in **Settings → Templates**.
- Pick the default there, or another one under a meeting's notes.
- A prompt can use `{{TITLE}}`, `{{DATE}}`, `{{SPEAKERS}}` and `{{TRANSCRIPT}}`.

## Obsidian

Monday can keep each meeting as a note in your [Obsidian](https://obsidian.md) vault. You write in the note in Obsidian. Monday adds its own block to it.

Monday's block holds:

- The summary and decisions.
- Action items, as Obsidian tasks.
- Named speakers, as `[[links]]`.
- The transcript, folded away. You can turn this off.

Monday never changes anything you wrote outside its block. Tasks you tick stay ticked when notes are written again.

### Set it up

1. Install Obsidian 1.15.1 or newer, and turn on its command line in Obsidian's settings.
2. In **Settings → Obsidian**, choose the vault, the folder, how notes are named, and a template from your vault.

### Make a note

- **Prep note in Obsidian** on a calendar event makes the note before the meeting.
- **Send to Obsidian** on any meeting makes or updates its note.
- Or turn on making a note as soon as a recording starts.

If Obsidian is closed, Monday waits and tries again. The meeting itself is never affected.

Obsidian notes are desktop only.
