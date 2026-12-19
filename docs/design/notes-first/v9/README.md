# Monday · Notes first V9

V9 adds a phone app to the approved V8 desktop. The desktop is unchanged.

## Open it

- **[preview.html](preview.html)** shows both apps, live, side by side. Switch between Mobile, Desktop and Both, and choose a screen size.
- **[index.html](index.html)** is the app itself. It fills the window and picks the layout that fits. Open this one on a real phone.

Both are single files. They need no server or network.

## How the phone app works

The note fills the screen. Everything else comes to it and goes away again.

- **Modes.** Meetings, Dictation, People and Calendar stay in a fixed bar at the bottom.
- **Sidebar.** The top left button opens a drawer for the current mode, as on the desktop. Meetings shows the meeting list. Dictation shows recent dictations and never meetings. People shows search. Calendar shows the month. Swiping right also opens it.
- **Next step.** The bar above the modes changes with the meeting. It offers Start recording, then Dictate and Live transcript, then playback and Transcript.
- **Transcript and Speakers.** These open in a bottom sheet over the lower part of the note. The note still scrolls above it. Drag the sheet or use its arrow to resize it. They appear only in Meetings.
- **Typing.** The modes make way for the keyboard. The note gets Heading, List, Task and Bold. Done closes the keyboard. An open sheet steps aside while you type.
- **Reading.** Scrolling down hides both bars. Scrolling up, tapping or reaching the end brings them back.
- **Back.** Following a link to another mode adds a Back button with the name of where you were. It restores your place and any open sheet. Choosing a mode at the bottom starts fresh.
- **Settings.** Categories fill the screen. Each opens its own page, with Back to the list and a close button.
- **Capture.** Recording and dictation share one row at the top of every screen, including Settings. In Dictation the pill holds the dictation controls.
- **Pill.** It floats over the sample Mail draft, above the modes or the keyboard.
- **Sideways.** The bars merge into one row and the sheet becomes a side panel.

Moving around never opens the keyboard. Only tapping a field, Edit notes or New meeting does.

## Why these choices

Obsidian's phone app informed the structure. This is not a copy of it.

Taken from Obsidian:

- a document under a light top bar, with the sidebar button at top left
- drawers over a dimmed note, with Settings inside the drawer
- a formatting row that replaces the bottom bar while typing
- bars that hide while reading
- part-height sheets

Changed for Monday:

- Obsidian's bottom bar has back, forward, new note, tabs and a menu. Monday has four fixed modes and no tabs, so it shows the modes.
- Obsidian uses a right sidebar for supporting panels. A bottom sheet keeps the note and a quote visible together.
- Format buttons have text labels.

Sources, read on 18 December 2026:

- [Mobile app](https://obsidian.md/help/mobile), [Sidebar](https://obsidian.md/help/sidebar) and [Settings](https://obsidian.md/help/settings) in Obsidian Help
- Mobile changelogs [1.11.0](https://obsidian.md/changelog/2025-12-10-mobile-v1.11.0/), [1.11.6](https://obsidian.md/changelog/2026-01-26-mobile-v1.11.6/), [1.16.0](https://obsidian.md/changelog/2026-12-02-mobile-v1.16.0/) and [1.16.1](https://obsidian.md/changelog/2026-12-09-mobile-v1.16.1/)
- Phone screenshots in the [App Store listing](https://apps.apple.com/us/app/obsidian-connected-notes/id1557175442). They show an older design than 1.16, whose native interface was read about but not seen.

## Limits

- All audio, dictation, calendar and Mail content is simulated. Nothing leaves the page. Reload resets it.
- The prototype redraws after most actions, which clears the browser's undo history. The production app should keep its live editors in place.
- It was tested in desktop Chrome with touch emulation, not on a phone. Safari, real keyboards, screen readers and system gestures are untested.
- The phone's own Back button or gesture leaves the page. A production app should connect it to the Back order above.
- Swipes act when you lift your finger. They do not follow it. Swipes need touch, but dragging the sheet works with a mouse.
- Buttons are at least 44 px, except calendar days, which are 39 px or wider and 44 px tall on the narrowest phone.
- A long meeting title stays on one line.
- The pill over another app is a picture of the idea. Phone systems limit what an app may draw over others.
- The on-screen keyboard in the viewer has letters and basic punctuation only.
- The viewer's two apps do not share edits.

V9 has not been reviewed by the council.

## Change and check it

Edit index.html, then rebuild the viewer, which holds a copy of it:

```powershell
node docs/design/notes-first/v9/build.cjs
node docs/design/notes-first/v9/verify.cjs
```

Set PLAYWRIGHT_MODULE and CHROME_PATH for other installations. The check runs offline and covers:

- **Desktop, 1260 × 960 and 728 × 780.** Every mode and Settings matches V8 pixel for pixel in both themes. All V8 desktop flows pass.
- **Phone, 390 × 840, 390 × 640, 320 × 680 and 844 × 390.** Drawers, sheet, Back, settings, modes, both captures, pill, typing, format buttons, reading and rotation. Notes, tasks, drafts and caret survive.
- **Every phone screen.** Nothing overflows, fixed controls avoid the safe areas, and no control is covered or too small.
- **Viewer, 1800, 728 and 390 wide.** Each size gives the app its true viewport, and the keyboard types into the note.
