# Monday · Notes first V10

V10 lets you swipe between panels on the phone. Swipe left for the left panel and right for the right panel. The modes stay at the bottom, and the desktop is unchanged from V9.

## Open it

- **[preview.html](preview.html)** shows both apps, live, side by side. Switch between Mobile, Desktop and Both, and choose a screen size.
- **[index.html](index.html)** is the app itself. It fills the window and picks the layout that fits. Open this one on a real phone.

With a mouse, use the viewer's Swipe left and Swipe right buttons. They send the app the same touches as a finger.

Both are single files. They need no server or network.

## Swipes

The app is a row of three: **left sidebar, note, right panel**. Each swipe moves one step in the direction your finger moves.

- **On the note, swipe left** to open the left sidebar for the current mode.
- **On the note, swipe right** to open the right panel. In Meetings this is the transcript, or Speakers if nothing has been recorded yet.
- **From the left sidebar, swipe right** to return to the note.
- **From the right panel, swipe left** to return to the note.
- **In a Settings page, swipe left** to return to the list of categories.

Dictation, People and Calendar have no right panel. Swiping right there says so and opens nothing.

**This direction was asked for, and it is the reverse of Obsidian.** In Obsidian, dragging right pulls in the left sidebar. Try it on a phone before building it. To reverse it, swap `left` and `right` in the `swipeTo(dx<0?'left':'right')` line of index.html, then update the hint and this page.

A swipe needs 60 px of mostly sideways movement. The first 10 px decide whether it is a swipe or a scroll. These are never swipes:

- scrolling, two fingers, and short or diagonal movement
- holding still before moving, or any movement while text is selected
- movement while typing in the note, title or draft
- movement that starts on a one-line text box, the playback slider, the row of people, or the header of a panel below the note

Every swipe has a button. The top left button opens the sidebar, and Transcript or Speakers opens the right panel. The close button, Escape and tapping the dimmed note all close a panel. Focus moves into the panel and back to its button.

A short hint sits above each page until your first swipe, or until you close it.

## How the phone app works

The note fills the screen. Everything else comes to it and goes away again.

- **Modes.** Meetings, Dictation, People and Calendar stay in a fixed bar at the bottom.
- **Sidebar.** The top left button opens a drawer for the current mode, as on the desktop. Meetings shows the meeting list. Dictation shows recent dictations and never meetings. People shows search. Calendar shows the month.
- **Next step.** The bar above the modes changes with the meeting. It offers Start recording, then Dictate and Live transcript, then playback and Transcript.
- **Transcript and Speakers.** These open as a panel from the right, only in Meetings. The arrow in its header moves it below the note, so you can read both. There you can drag its header to resize it. Drag it to the top for the right panel again, or to the bottom to close it.
- **Typing.** The modes make way for the keyboard. The note gets Heading, List, Task and Bold. Done closes the keyboard. A panel below the note steps aside while you type.
- **Reading.** Scrolling down hides both bars. Scrolling up, tapping or reaching the end brings them back.
- **Back.** Following a link to another mode adds a Back button with the name of where you were. It restores your place and any open panel. Choosing a mode at the bottom starts fresh.
- **Settings.** Categories fill the screen. Each opens its own page, with Back to the list and a close button.
- **Capture.** Recording and dictation share one row at the top of every screen, including Settings. In Dictation the pill holds the dictation controls.
- **Pill.** It floats over the sample Mail draft, above the modes or the keyboard.
- **Sideways.** The bars merge into one row and the right panel sits beside the note.

Moving around never opens the keyboard. Only tapping a field, Edit notes or New meeting does.

## Why these choices

Obsidian's phone app informed the structure. This is not a copy of it.

Taken from Obsidian:

- a document under a light top bar, with the sidebar button at top left
- drawers over a dimmed note, with Settings inside the drawer
- a formatting row that replaces the bottom bar while typing
- bars that hide while reading
- a sidebar on each side, reached by swiping

Changed for Monday:

- Obsidian's bottom bar has back, forward, new note, tabs and a menu. Monday has four fixed modes and no tabs, so it shows the modes.
- Swipes go the other way, as described above.
- The right panel can move below the note, to keep the note and a quote visible together.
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
- Panels open when you lift your finger. They cannot follow it, because in this direction they arrive against its movement.
- Phone systems may take swipes that start at the very edge of the screen. Start a little further in.
- With text selected, swipes stay off until you tap to clear the selection.
- Native text selection handles were not tested. The checks cover holding still first and an existing selection.
- Swiping on a phone held sideways was not tested. The panels and buttons were.
- Buttons are at least 44 px, except calendar days, which are 39 px or wider and 44 px tall on the narrowest phone.
- A long meeting title stays on one line.
- The pill over another app is a picture of the idea. Phone systems limit what an app may draw over others.
- The on-screen keyboard in the viewer has letters and basic punctuation only.
- The viewer's two apps do not share edits.

V10 has not been reviewed by the council.

## Change and check it

Edit index.html, then rebuild the viewer, which holds a copy of it:

```powershell
node docs/design/notes-first/v10/build.cjs
node docs/design/notes-first/v10/verify.cjs
```

Set PLAYWRIGHT_MODULE and CHROME_PATH for other installations. The check runs offline in about 25 seconds. It opens one page at a time, takes no screenshots, stops itself after 150 seconds, and confirms that its browser has closed. It covers:

- **Swipes, 390 × 840 and 320 × 680.** Real touches through Chrome, in every direction and mode. Scrolling, selection, typing, the slider and resizing are left alone.
- **Desktop, 1260 × 960.** Markup, positions, colours and touch behaviour match V9 in every mode, in the dark theme. V9's longer desktop flows and its screenshot comparison were not repeated.
- **Phone, 390 × 840, 320 × 680 and 844 × 390.** V9's phone flows, updated for the right panel.
- **Viewer, 1800 and 390 wide.** Screen sizes, swipe buttons and keyboard.
