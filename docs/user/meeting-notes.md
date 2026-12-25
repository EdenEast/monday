# Meeting notes

Monday can write notes from a meeting's transcript: a summary, decisions and action items. Each item links back to the lines it came from.

Notes are off until you choose who writes them.

## Choose who writes notes

Pick a provider in **Settings → Meeting notes**.

- **Ollama** runs a local language model on your computer. It can also use cloud models. Install [Ollama](https://ollama.com) and pull a model first. When Ollama runs on this computer with a local model, nothing leaves it.
- **Claude** uses your installed Claude Code (`claude`) and your own subscription.
- **Codex** uses your installed Codex (`codex`) and your own subscription.
- **Gemini** uses your installed Antigravity (`agy`) and your own Google account.

Claude, Codex and Gemini send the transcript to Anthropic, OpenAI or Google. Monday tells you before it does, and the button on the meeting names where it goes. Monday never holds an API key.

Set up each provider in **Settings → Providers**. See [Providers](providers.md).

For Ollama, also choose a model in **Settings → Meeting notes**. Monday lists the models your Ollama has.

Gemini's app, Antigravity, also keeps a copy of the transcript on your computer. Monday cannot delete all of it. Settings and the button on the meeting say so.

## Write notes

1. Open a finished meeting.
2. In its notes panel, check the provider and template. They start as your defaults, and you can pick others for this meeting. If the meeting already has notes, the template starts as the one that wrote them.
3. Choose **Write notes**. If the meeting already has notes, the button says **Rewrite notes**.

With Claude, Codex or Gemini, the button says where the transcript goes instead, such as **Send to Gemini**. With Ollama on another computer, it says **Send to Ollama**.

With an Ollama cloud model on your own computer, the button still says **Write notes** or **Rewrite notes**, even though the transcript goes to Ollama's servers.

Writing notes again replaces the notes Monday wrote. **My notes** are never changed.

Claude, Codex and Gemini only write notes when you choose the button. With Ollama on your own computer, Monday can also write notes as soon as each meeting is ready. Turn this on with **Write notes automatically**.

Monday checks Ollama's address, not its model. If you pick an Ollama cloud model, automatic notes send each transcript to Ollama's servers. Use a local model, or turn off Ollama's cloud features, before you turn this on.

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
