# Meeting notes

Monday can write a summary from a meeting's transcript, in the sections its template asks for, such as an overview, decisions and action items. Each item links back to the lines it came from.

Summaries are off until you choose a language model to write them.

## Choose a language model

Choose it under **New meeting**, in **Models for new meetings**. You can also choose one for a single meeting when you write its summary.

These can write summaries:

- **Ollama** runs a local language model on your computer. It can also use cloud models. Install [Ollama](https://ollama.com) and pull a model first. When Ollama runs on this computer with a local model, nothing leaves it.
- **Claude** uses your installed Claude Code (`claude`) and your own subscription.
- **Codex** uses your installed Codex (`codex`) and your own subscription.
- **Gemini** uses your installed Antigravity (`agy`) and your own Google account.

Claude, Codex and Gemini send the transcript to Anthropic, OpenAI or Google. Monday tells you before it does. Monday never holds an API key.

Set up each provider in **Settings → Providers**. See [Providers](providers.md).

For Ollama, Monday lists the models your Ollama has.

Gemini's app, Antigravity, also keeps a copy of the transcript on your computer. Monday cannot delete all of it. Monday says so before it sends.

The small models on this device are not offered for summaries yet.

## Write a summary

1. Open a finished meeting.
2. Under **Summary**, choose **Create summary…**. If the meeting already has one, it says **Rewrite summary…**.
3. Check the language model and the template. They start as your defaults. If the meeting already has a summary, the template starts as the one that wrote it.
4. Choose the button at the bottom. It says where the transcript goes, such as **Send to Claude**.

With an Ollama cloud model on your own computer, Monday cannot tell that the transcript goes to Ollama's servers.

The summary shows each section under its heading, with Markdown formatting such as bold text, like **My notes**. Tasks show as boxes, which you tick in Obsidian.

Writing again replaces the summary Monday wrote. **My notes** are never changed.

If you transcribe the meeting again after its summary was written, Monday says the summary may be out of date.

Claude, Codex and Gemini only write a summary when you ask. With Ollama on your own computer, Monday can also write the summary as soon as each meeting is ready. Turn this on with **Write notes automatically**, in **Settings → Meeting notes**, or in the **Notes** section while a meeting records.

Monday checks Ollama's address, not its model. If you pick an Ollama cloud model, automatic notes send each transcript to Ollama's servers. Use a local model, or turn off Ollama's cloud features, before you turn this on.

## Templates

A template is the prompt the model gets. It also decides the sections of the summary. Monday comes with four:

- **General**: Summary, Decisions and Action items.
- **1:1**: What we discussed, Feedback and advice, and Next steps.
- **Job interview**: the candidate's answers, the candidate's questions, the role and hiring process, and Next steps. It works whether you are the interviewer or the candidate. It never rates the candidate.
- **Design review**: Outcome, Proposal, Concerns and open questions, and Action items.

Edit them, or add your own, in **Settings → Templates**. Pick the default in **Settings → Meeting notes**, or another one when you write a meeting's summary.

A template is written in Markdown:

- Each line that starts with `## ` is a section, such as `## Risks`.
- End a section's heading with `(tasks)` to make its items tasks, such as `## Next steps (tasks)`. Tasks go to the person's page, and to Obsidian as tasks.
- Under each heading, say what goes in that section.
- A template with no `## ` lines gets Summary, Decisions and Action items.
- A template can have up to eight sections. Each needs its own name.
- A prompt can use `{{TITLE}}`, `{{DATE}}`, `{{SPEAKERS}}` and `{{TRANSCRIPT}}`. Without `{{TRANSCRIPT}}`, the transcript goes just before the first section.

If you already use `## ` lines in a template for something else, they now become sections.

Monday's rules for every summary are always added for you. The model writes only what the transcript says, in its language, and leaves a section empty when nothing fits.

## Obsidian

Monday can keep each meeting as a note in your [Obsidian](https://obsidian.md) vault. You write in the note in Obsidian. Monday adds its own block to it.

Monday's block holds:

- The summary, one heading for each section.
- Action items and other tasks, as Obsidian tasks.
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
