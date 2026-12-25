# Providers

A provider is what runs a language model for Monday. Language models write meeting notes, tidy dictation, and rewrite text in command mode.

Speech recognition is separate. It always runs on your computer. See [Models](models.md).

Set up providers in **Settings → Providers**.

## The providers

- **This device.** Small models that run inside Monday. Download them in **Settings → Models**. Nothing leaves your computer.
- **Ollama.** Runs larger local models on your computer, or on another one you own. It can also use cloud models.
- **Claude.** Your own Claude subscription, through Anthropic's Claude Code.
- **Codex.** Your own ChatGPT subscription, through OpenAI's Codex.
- **Gemini.** Your own Google account, through Google's Antigravity.

Claude, Codex and Gemini use the subscription you already pay for. Monday never asks for or keeps an API key.

## What each provider can do

- **Meeting notes:** Ollama, Claude, Codex or Gemini.
- **Dictation modes:** this device, Ollama, Claude, Codex or Gemini.
- **Command mode:** this device, Ollama, Claude, Codex or Gemini.

On this device, S1-mini and Spokenly Cleanup 1 can only tidy dictation. They cannot follow your own instructions or rewrite text. Use a Qwen model for those.

## Ollama

1. Install [Ollama](https://ollama.com).
2. Pull a model, such as `ollama pull qwen3.5:2b`.
3. In **Settings → Providers**, check the server address. Choose **Refresh** to look again, or **Connect** after typing a new address.

On a computer, the address is `http://localhost:11434` unless you change it. Monday lists the models Ollama has.

Then choose which Ollama model to use where you use it. For meeting notes, that is **Settings → Meeting notes**.

On a phone, enter the address of a computer on your network that runs Ollama, such as `http://192.168.1.10:11434`.

Ollama on your own computer keeps your text on it, with a local model. It can also run cloud models, which send your text to Ollama's servers. Use a local model, or turn off Ollama's cloud features, to keep your text on your computer. Ollama on another computer counts as sending your text away. Only Ollama on your own computer can write notes automatically.

## Claude, Codex and Gemini

Monday runs the command-line tool you already have installed:

- Claude: `claude` (Claude Code).
- Codex: `codex`.
- Gemini: `agy` (Antigravity).

**Settings → Providers** shows each one's status:

- **Ready:** it works.
- **Not signed in:** choose **Sign in** to sign in with your own account. On Windows this opens a new window.
- **Not installed:** install the tool, then choose **Check again**.
- **Could not check:** Monday says why.

Each request runs in an empty folder:

- Claude runs with its tools turned off.
- Gemini runs with every tool blocked.
- Codex runs in a read-only sandbox, so it cannot change your files.

These providers are desktop only.

### Choosing a model

You choose the model where you use the provider: in a dictation mode, in command mode, or for Ollama notes in **Settings → Meeting notes**. For Claude and Codex you can also choose how long the model thinks first. Less thinking is faster.

You can type a model's name, so a new model works before Monday lists it.

## When your text leaves your computer

Claude, Codex and Gemini send your text to Anthropic, OpenAI or Google.

Monday warns you when your text goes to Claude, Codex, Gemini or Ollama on another computer:

- Settings name the company that gets your text.
- A meeting's button says where its transcript goes, such as **Send to Claude**.
- For Gemini, settings and the button also say that Antigravity keeps a copy on your computer.
- The dictation overlay says when a mode sends your words away. If you turn the overlay off, check the mode in **Settings → Dictation** instead.

Monday never sends a meeting to these providers without a click.

**Ollama cloud models are the exception.** Monday cannot tell a cloud model on your own Ollama from a local one. With a cloud model, your text goes to Ollama's servers with no warning:

- Meeting notes, including **Write notes automatically**, which sends without a click.
- Dictation modes and command mode.

Use a local Ollama model if your text must stay on your computer.

Antigravity keeps a copy of each text on your computer. Monday cannot delete all of it.

See [Privacy and your data](privacy-and-data.md) for everything that can leave your computer.
