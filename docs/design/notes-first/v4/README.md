# Monday · Notes first V4

Open [index.html](index.html) directly in Chrome. Everything runs locally.

## Try the workspace

- Use the outer ribbon to switch modes. The two panel icons in the centre strip collapse the side panes independently. The ribbon stays available.
- Drag any tab onto another pane. Drop onto a tab to insert before it. Drop onto an empty pane or its content to append. The highlighted pane names the destination.
- Select a tab and use **•••** to move or close it, or reset the layout. **+** opens a closed view in that pane or takes you to an existing tab.
- Each view has one home. Meetings is the searchable list. Note, Transcript and Speakers follow the same selected meeting. Closing a view keeps edits, task checks, draft text and capture state. Reset restores the default arrangement.
- Below 950 px, Left, Centre and Right show one pane at a time. A persistent selector leaves more space for editing than three compressed columns. Use the move menu on touch screens.
- Settings uses a focused workspace so category names and controls remain readable even with both docks open. Search matches categories and common option names. At 660 px and below, choose a category and use Back to return. Escape dismisses a menu or backs out of settings before cancelling dictation.

## Try capture

Open Calendar, select Beta check-in and start recording. Sample lines arrive over 15 seconds. Start dictation while recording or paused. Both controls stay visible while you move tabs or change settings.

Finish appends a sample to practice text and history. Use again appends to the draft. Undo clear restores up to ten entries. Starting recording cancels pending standalone dictation. Stopping recording leaves dictation available.

Settings → Dictation → Record dictation in meetings starts off. A phrase enters the transcript only when inclusion is enabled and the meeting is recording at Finish. Neither choice mutes a call app.

## Limits

Reload resets the session. One meeting is selected at a time. Docking stays inside the workspace. Pane widths are fixed proportions. Playback is silent and pauses when its player disappears. The standalone file fills the window. Embedded previews use a transparent page with a fluid-width 770 px frame, or 740 px on phones.

No real audio, calendar, model, clipboard, export, integration, network or system shortcuts run. The sample treats each dictated phrase as a single event. Fonts use installed faces and offline fallbacks.

## Offline verification

Run from the repository root. Override PLAYWRIGHT_MODULE and CHROME_PATH for other installations.

```powershell
node docs/design/notes-first/v4/verify.cjs
```

The script exercises actual desktop drags between all three panes and checks menu moves, close and reopen, reset, settings, focus, playback, search, note edits and concurrent capture at 1260 × 960, 728 × 780, 390 × 840, 320 × 680 and 390 × 640. It checks for page errors and external requests. It does not establish full accessibility compliance.
