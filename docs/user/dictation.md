# Dictation

Speak into any app. Stenna turns your speech into text and pastes it where you are typing.

Speech recognition runs on your computer. A mode can send the text elsewhere to tidy or rewrite it.

Dictation is desktop only.

![The Dictation screen, with recent dictations and a practice box.](https://github.com/EdenEast/stenna/raw/media/screenshots/dictation.png)

## Dictate

The keys on this page are the Windows defaults. On a Mac, `Ctrl+Alt` is `⌃⌥`. On Linux, use the keys you set up. See [Shortcuts](shortcuts.md#linux).

- **Hold** `Ctrl+Alt+D` while you talk. Let go to paste.
- **Tap** it to talk hands-free. Tap again to finish.
- `Escape` cancels on Windows. On Linux, use your cancel shortcut. See [Shortcuts](shortcuts.md#linux).
- You can also click ✕ on the overlay to cancel.

A small overlay shows when Stenna is listening and writing.

The text is pasted only into the window you started in. If you switched windows, the text is copied instead, and the overlay says so.

## Paste again

- `Ctrl+Alt+V` pastes your last dictation again, wherever you are now. On a Mac it is `⌃⌥V`.
- The tray menu can copy it.
- The **Dictation** screen lists your last 10 dictations, with **Copy** and **Write again as…**. They are kept in memory only, and are gone when Stenna quits.

## Modes

A mode decides how your words are written. The app you are typing in picks the mode.

- **Everyday** covers every app until you add other modes.
- Add a mode on the **Dictation** screen, such as Chat for Slack or Email for Outlook.
- A mode can type your exact words, tidy them in a style, or follow your own instructions.
- Each mode has its own voice model and language model. Choose them in the mode, under **Models**. A voice model can be **Same as meetings**.

To change mode while you talk, press `Ctrl+Alt+S`. Press it again to move down the list. The whole dictation is written in the mode you end on.

A picked mode is used once. Turn on **Keep the mode I pick** to keep it for that app until Stenna quits.

### Tidying up

A tidying mode removes filler words such as "um", fixes punctuation, and can turn spoken lists into lists.

It uses a small language model on your computer. S1-mini is the default. See [Models](models.md#language-models) for the others.

A mode can also use Ollama, or your own Claude, Codex or Gemini account. Stenna says when a mode sends your words away. It cannot tell for an Ollama cloud model on your own computer. See [Providers](providers.md#when-your-text-leaves-your-computer).

If a model fails or is too slow, Stenna pastes your words as you said them. You never lose a dictation.

## Command mode

Rewrite selected text by saying what you want.

1. Select text in any app.
2. Hold `Ctrl+Alt+E` and say an instruction, such as "make it shorter" or "translate to French".
3. Let go. Stenna pastes the rewrite over the selection.

Undo in that app brings back the original.

Command mode is off until you choose what rewrites. Choose it on the **Dictation** screen, under **Command mode**. It can be a Qwen model on this device, Ollama, Claude, Codex or Gemini. See [Providers](providers.md).

## Words and snippets

Use **Settings → Words** for words the model gets wrong.

- A **fix** corrects a name or term, such as "cube ernetes" to Kubernetes. Fixes apply to meetings and dictation.
- A **snippet** turns a phrase into longer text when you dictate, such as "insert my address".

A meeting transcribed before you added a fix offers **Update transcript**.

## Paste settings

In **Settings → Dictation** you can choose:

- The paste keys: `Ctrl+V`, `Ctrl+Shift+V`, `Shift+Insert`, or copy only.
- A different paste key for a single app, such as a terminal.
- Whether to add a space, or press Enter, after pasting.
- Whether to show the overlay, and where.
- How long the speech model stays loaded (unloads after 5 minutes unused by default; you can also choose 30 minutes or Always).
- Whether your dictation is kept in a meeting's recording.

### App names

When you pick an app, use its executable name on Windows, such as `WindowsTerminal.exe`. On Linux use its Wayland app ID, such as `org.wezfurlong.wezterm`. Case and the `.exe` or `.desktop` ending are ignored.

On Linux, Stenna finds the app in front with `hyprctl` (Hyprland), `swaymsg` (Sway), `niri` (Niri) or `kdotool` (KDE). Where it cannot tell, such as on stock GNOME, the default mode and paste key are used.

Pasting on Linux needs `wl-copy`, `wl-paste`, and `wtype` or `ydotool`.

Stenna only pastes when it can tell the window has not changed. Where it cannot tell which window is in front, such as on stock GNOME, the text is copied instead. Paste it yourself with your paste keys.

## Limits

- Windows does not let Stenna paste into an app run as administrator. The text stays on the clipboard, and the overlay says so.
- Only plain text is put back on the clipboard after pasting. An image on the clipboard is lost.

## On a Mac

macOS support is experimental and not supported yet.

To paste with `⌘V`, and to read your selection for command mode, Stenna must be allowed to press keys.

1. Dictate once. macOS asks whether Stenna may control your computer.
2. Open **System Settings → Privacy & Security → Accessibility**.
3. Turn on **Stenna**.

Until then, Stenna copies the text instead of pasting it. The overlay says so. Paste it yourself with `⌘V`.

`⌘V` is pressed by its position on the keyboard. On a Dvorak layout that is the wrong key, so set **Paste key** to **Copy only** in **Settings → Dictation**.
