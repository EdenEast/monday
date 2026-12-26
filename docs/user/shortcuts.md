# Shortcuts

These are the default shortcuts on Windows. They work from any app. Change them in **Settings → Shortcuts**.

On a Mac, `Ctrl+Alt` is `⌃⌥`, and paste last is `⌃⌥V`. See [macOS](#macos).

On Linux, how shortcuts work depends on your desktop. See [Linux](#linux).

- `Ctrl+Alt+R`: start or stop recording.
- `Ctrl+Alt+P`: pause or resume recording.
- `Ctrl+Alt+M`: mark a moment.
- `Ctrl+Alt+D`: dictate. Hold to talk, or tap for hands-free.
- `Ctrl+Alt+S`: change dictation mode, while dictating.
- `Ctrl+Alt+E`: command mode. Rewrite selected text.
- `Ctrl+Alt+V`: paste the last dictation again.
- `Escape`: cancel a dictation. Stenna only takes `Escape` while you dictate.

You can also cancel a dictation by clicking ✕ on the overlay.

A shortcut must include `Ctrl`, `Alt` or the Windows key. On a Mac, it must include `⌃`, `⌥` or `⌘`.

## From a script

Each shortcut is also a command. Stenna must already be running for these commands to work.

```sh
stenna toggle             # start or stop recording
stenna pause
stenna mark
stenna dictate            # start or finish a dictation
stenna command
stenna change-mode
stenna cancel
stenna paste-last
```

`stenna reset-appearance` turns off your themes and CSS snippets. It works whether or not Stenna is running.

On Windows the program is `stenna.exe`. Use its full path if your system cannot find it.

With the AppImage, use the AppImage's full path in place of `stenna`, such as `~/Applications/Stenna_0.1.0_amd64.AppImage toggle`.

## macOS

macOS support is experimental and not supported yet.

- The shortcuts are the Windows ones, with `⌃⌥` in place of `Ctrl+Alt`.
- Paste last is `⌃⌥V`.
- To paste, and for command mode, Stenna must be allowed to press keys. See [Dictation on a Mac](dictation.md#on-a-mac).

## Linux

Wayland only lets the desktop itself own global shortcuts, so this depends on your desktop.

- **KDE Plasma and GNOME 48 or newer.** Stenna registers its shortcuts for you, including hold-to-talk. **Settings → Shortcuts** opens your desktop's shortcut settings.
- **Hyprland.** Stenna registers the shortcut IDs `app.stenna.Stenna:record`, `pause`, `mark`, `dictate`, `paste-last`, `command`, `change-mode` and `cancel`. Bind them with `global` binds in `hyprland.conf`.
- **Other desktops.** Bind a key to one of the commands above in your desktop's settings. Hold-to-talk is not available this way: tap to start and tap again to finish.

`Escape` does not cancel a dictation on Linux, because Wayland does not let Stenna see it. Set a **Cancel dictation** shortcut, bind a key to `stenna cancel`, or click ✕ on the overlay.
