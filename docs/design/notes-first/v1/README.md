# Monday · Notes first

Open [index.html](index.html) directly in a browser. Start in Roadmap sync. Choose Calendar and then Beta check-in to prepare a meeting. Start recording, visit Dictation, then stop from the header to return to the note.

## Design choices

- The original comparison established the document as the starting point. The meeting keeps its editable notes through preparation, recording and review. Only review adds the player. The current recording follows you across sections.
- The navigation rail keeps the transcript beside the note at 728 pixels. Below 661 pixels the transcript becomes a drawer, preserving a readable line width. Escape closes an open drawer.
- The default Obsidian theme informed the neutral surfaces, fine dividers and restrained violet selection. Reading settings change note size and line spacing independently of theme.
- People and Calendar open the same meeting record. The schedule uses sample events. Dictation uses the app’s practice box, ten-entry history and cleanup styles. “Original” means cleanup is off. “Use again” puts text back in the practice box without changing the system clipboard.

## Scope

Only local example data is used. Reloading resets the session. The timer, waveform, transcript excerpts and dictation results are simulations. The player is silent. New recordings keep your notes and a sample transcript without generating a summary. Calendar, audio sources, notes provider and vault settings are illustrative summaries. No system settings, files, microphones, network services or models are accessed by the page.

## Verification

Run from the repository root with Node and Playwright installed. Set PLAYWRIGHT_MODULE to an existing Playwright package directory and CHROME_PATH to a compatible browser executable if needed.

```powershell
$env:PLAYWRIGHT_MODULE = 'D:/dev/workspace/app/monday/crates/monday/node_modules/playwright'
$env:CHROME_PATH = 'C:/Program Files/Google/Chrome/Application/chrome.exe'
node docs/design/notes-first/verify.cjs
```

The offline checks passed at 1260, 728, 390 and 320 pixels. They cover playback and seeking, notes and tasks, speaker links, meeting search, calendar preparation, recording across sections, dictation, reading preferences, theme changes and new meetings. The checks reject page errors, non-file requests and horizontal overflow in the main containers. They do not establish full accessibility compliance.

