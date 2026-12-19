# Monday · Notes first V2

Open [index.html](index.html) directly in Chrome. Choose Calendar, open Beta check-in, edit the title and start recording. Watch the sample transcript for 15 seconds. Visit another page and stop from the top strip to return to the editable review.

## What changed

- Recording, pause and dictation share one persistent strip. Finish one capture before starting another. This removes V1’s option to include simultaneous dictation in a meeting.
- The standalone workspace fits the window. Notes and transcript scroll independently above aligned footers. Embeds keep a transparent outer page and a fluid-width frame, 770 px tall or 740 px on phones.
- Reading preferences apply to the preview, notes and transcript. The default measure is 64 characters, constrained by the pane. Installed fonts take priority. Settings lists offline substitutes.
- Search remembers the query and matches titles, people, tags and transcript text. Calendar and navigation use the same date groups.
- Use again appends to the practice text. Undo clear restores history within the ten-entry limit. Escape dismisses drawers and returns focus to the opener.

## Limits

Reload resets all data. Playback is silent. Audio, live lines, calendar events, models and integrations are examples. Settings change local selections only. No microphone, filesystem integration, clipboard, network, model or system shortcut is used.

## Offline verification

Run from the repository root with Node, Playwright and Chrome. Adjust the paths for another installation.

```powershell
$env:PLAYWRIGHT_MODULE = 'D:/dev/workspace/app/monday/crates/monday/node_modules/playwright'
$env:CHROME_PATH = 'C:/Program Files/Google/Chrome/Application/chrome.exe'
node docs/design/notes-first/v2/verify.cjs
```

The suite exercises recording, playback, editing, people, search, focus, dictation recovery, settings and layout at 1260 × 960, 728 × 780, 390 × 840, 320 × 680 and 390 × 640. It checks for page errors and external requests. These checks do not establish full accessibility compliance.
