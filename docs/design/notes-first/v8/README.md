# Monday · Notes first V8

Open [index.html](index.html) directly in Chrome. Everything runs locally.

V8 fixes the main view in place. The ribbon chooses Meetings, Dictation, People or Calendar, and the main view shows only that. It cannot be dragged, closed or turned into a tab. Dictation never shows the meeting list.

This replaces the movable tabs in V4 to V7. The code for moving, closing and reopening every view is gone.

## The three parts

- **Main mode.** One fixed centre view, chosen from the ribbon.
- **Context sidebar.** The left sidebar belongs to the current mode.
  - Meetings: search and the meeting list.
  - Dictation: recent dictations, with Use again, Clear and Undo clear.
  - People: search and the people list.
  - Calendar: a month to choose a day.
- **Supporting panels.** Transcript and Speakers belong to the selected meeting. They appear only in Meetings. They are the only parts that can change sides.

## Try the modes

- Switch modes from the ribbon. Each mode remembers its sidebar, search, selection and scroll position. Notes, task checks, the draft and any capture stay as they were.
- The top ribbon button opens or closes the left sidebar for the current mode. The Monday mark sits below Settings.
- Choose a speaker to open that person in People. Choose a day in Calendar to see its meetings and the days after it.
- Settings keeps the two-pane layout with categories on the left. Closing it returns to the mode you came from.

## Move a supporting panel

1. Drag **Transcript** or **Speakers**. Two areas appear, Dock left and Dock right.
2. Drop on a side. Dropping on the main view changes nothing.

Without dragging, use **•••** on the panel and choose **Move to left side** or **Move to right side**. This works with touch and the keyboard. **Reset meeting panels** puts both back on the right and changes nothing else.

A panel on the left sits below the meeting list, so both stay visible. If both panels are on the left, the right column and its button disappear.

Below 950 px, one area shows at a time. Meetings offers List, Note, Transcript and Speakers. Other modes offer two areas each. Panels have no side at this size, so there is no move menu. The wide arrangement returns when the window grows. On a narrow window, choosing the current mode again in the ribbon goes to its first area.

## Try the floating pill

Choose Dictation. The pill floats over a simulated Mail draft. Select its microphone to start, then use the check mark to finish or the cross to cancel. Finish shows “Writing…” for 1.2 seconds and ignores repeated presses.

Escape cancels when no menu or settings page is open. It keeps your caret, selection and scroll in the field you are editing. The capture bar controls the same session from any mode.

## Try capture

Open Calendar, select Beta check-in and start recording. Sample lines arrive over 15 seconds. Start dictation while recording or paused. Recording and dictation keep separate controls, and both stay visible in every mode and in settings.

Starting a recording cancels standalone dictation. Stopping one leaves dictation available. Settings → Dictation → **Record dictation in meetings** starts off. A phrase enters the transcript only when this is on and the meeting is recording at Finish. Neither choice mutes a call app.

## Limits

- The prototype redraws the screen after most actions. This clears the browser's own undo history, so Ctrl+Z may not restore earlier typing. The production app should keep its live editors in place.
- Reload resets the session. One meeting is selected at a time. Calendar covers December 2026 only.
- Column widths are fixed. Playback is silent and pauses when its player leaves the screen.
- Finishing dictation from the capture bar in People or Calendar opens Dictation to show the text, unless a meeting is recording.
- No real audio, calendar, model, clipboard, export, integration, network or system shortcuts run. Fonts use installed faces and offline fallbacks.

The file fills the window when opened directly. Embedded previews use a transparent page with a fluid-width 770 px frame, or 740 px on phones.

V8 has not been reviewed by the council.

## Offline verification

Run from the repository root. Override PLAYWRIGHT_MODULE and CHROME_PATH for other installations.

```powershell
node docs/design/notes-first/v8/verify.cjs
```

The script runs at 1260 × 960, 728 × 780, 390 × 840, 320 × 680 and 390 × 640. It checks that:

- the main view has no draggable, closeable or droppable parts, and dropping a panel on it changes nothing
- Dictation, People and Calendar show their own sidebar, with no meeting list or supporting panel
- panels move both ways by real mouse drag and by keyboard menu, and Reset works (wide window only)
- switching modes keeps edits, tasks, searches, sidebar state, panel sides and both captures
- all settings categories, search and labels work
- pill, capture, inclusion, repeated Finish, playback and Escape focus behave as before
- crossing the compact breakpoint keeps the note caret and text
- nothing overflows, throws an error or makes an external request

It does not test touch hardware, screen readers or other browsers. It does not establish full accessibility compliance.
