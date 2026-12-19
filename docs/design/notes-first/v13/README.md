# Monday · Notes first V13

V13 fixes one problem the council found in V12. The design has not changed.

- **Opening Transcript shows the current quote.** The panel scrolls just enough to show the words at the playback time. In V12, a phone held sideways showed only the speaker's name.
- **If the quote is taller than the panel,** it starts at the first words.
- **Your own scrolling is kept.** Once you scroll the quote out of view, later redraws leave the panel alone. Closing and reopening it returns to the current quote.
- **Nothing else moves.** The note does not scroll, and focus goes where it did before.

## Open it

- **[preview.html](preview.html)** shows both apps, live, side by side. Switch between Mobile, Desktop and Both, and choose a screen size.
- **[index.html](index.html)** is the app itself. It fills the window and picks the layout that fits. Open this one on a real phone.

With a mouse, use the viewer's Swipe left and Swipe right buttons. They send the app the same touches as a finger.

Both are single files. They need no server or network.

## Swipes

The app is a row of three: **left sidebar, note, right panel**. Each swipe moves one step along that row. The directions match Obsidian. The panel opens or closes when you lift your finger, and does not follow it.

- **On the note, swipe right** to open the left sidebar for the current mode.
- **On the note, swipe left** to open the right panel. In Meetings this is the transcript, or Speakers if nothing has been recorded yet.
- **From the left sidebar, swipe left** to return to the note.
- **From the right panel, swipe right** to return to the note.
- **In a Settings page, swipe right** to return to the list of categories.

Dictation, People and Calendar have no right panel. Swiping left there says so and opens nothing.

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
- **Transcript and Speakers.** These open as a panel from the right, only in Meetings. The arrow in its header moves it below the note, so you can read both. There it has one fixed height. You can drag its header, and it settles when you let go. Near the top it becomes the right panel again. Near the bottom it closes. Anywhere between, it returns to its fixed height.
- **Typing.** The modes make way for the keyboard. The note gets Heading, List, Task and Bold. Done closes the keyboard. A panel below the note steps aside while you type.
- **Reading.** Scrolling down hides both bars. Scrolling up, tapping or reaching the end brings them back.
- **Back.** Following a link to another mode adds a Back button with the name of where you were. It restores your place, the playback time and any open panel. Playback stays paused. Choosing a mode at the bottom starts fresh.
- **Settings.** Categories fill the screen. Each opens its own page, with Back to the list and a close button.
- **Capture.** Recording and dictation share one row at the top of every screen, including Settings. In Dictation the pill holds the dictation controls.
- **Pill.** It floats over the sample Mail draft, above the modes or the keyboard.
- **Sideways.** The bars merge into one row and the right panel sits beside the note. It cannot move below the note there.

## Which layout you get

- **Phone:** any window up to 660 px wide. Also a window up to 500 px tall, if it is under 950 px wide or on a touch screen whose short side is 500 px or less.
- **Compact desktop:** other windows under 950 px wide, such as 728 × 780.
- **Wide desktop:** everything else. A tablet stays here when its keyboard makes the window short.

## Compact desktop

This is the current behaviour at 728 × 780, checked in both themes:

- The ribbon is on the left, a switch is across the top, and one area fills the rest above the status line.
- Meetings has List, Note, Transcript and Speakers. Dictation, People and Calendar have two areas each and never show meeting panels.
- Every mode and area can be reached with the keyboard, and focus stays on the control you used.
- Settings shows its categories and page together. Escape returns to the mode you came from.
- Nothing overflows or is covered. Button text has at least 4.5:1 contrast and icons 3:1.
- Both themes have identical positions.

Its markup, positions and colours match V11. An older screenshot comparison with V8 gave inconsistent results at this size. That comparison was not repeated, so **matching V8 pixel for pixel remains unproven**.

Moving around never opens the keyboard. Only tapping a field, Edit notes or New meeting does.

## Why these choices

Obsidian's phone app informed the structure. This is not a copy of it.

Taken from Obsidian:

- a document under a light top bar, with the sidebar button at top left
- drawers over a dimmed note, with Settings inside the drawer
- a formatting row that replaces the bottom bar while typing
- bars that hide while reading
- a sidebar on each side, and the direction you swipe to reach it

Changed for Monday:

- Obsidian's bottom bar has back, forward, new note, tabs and a menu. Monday has four fixed modes and no tabs, so it shows the modes.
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
- Large sideways phones are recognised by touch and screen size. This was checked with emulated screens, not real phones or tablets.
- Phone systems may take swipes that start at the very edge of the screen. In some browsers, swiping right from the left edge goes Back. Start a little further in.
- With text selected, swipes stay off until you tap to clear the selection.
- Native text selection handles were not tested. The checks cover holding still first and an existing selection.
- Buttons are at least 44 px, except calendar days, which are 39 px or wider and 44 px tall on the narrowest phone.
- A long meeting title stays on one line.
- The pill over another app is a picture of the idea. Phone systems limit what an app may draw over others.
- The on-screen keyboard in the viewer has letters and basic punctuation only.
- The viewer's two apps do not share edits.
- The viewer's swipe buttons were checked in Chrome only. They need a browser that lets a page create touch events, which desktop Firefox may not.
- Turning the phone with the transcript already open can leave the current quote out of view. Reopening the panel shows it.

V13 has not been reviewed by the council.

## Change and check it

Edit index.html, then rebuild the viewer, which holds a copy of it:

```powershell
node docs/design/notes-first/v13/build.cjs
node docs/design/notes-first/v13/verify.cjs
```

**The full check below was not run for V13.** It is copied from V12, with its paths updated, and has no test for the new scrolling. V13 had one short Chrome check of opening the transcript at 844 × 390, 390 × 840 and 1260 × 960. Other results described on this page come from V12.

Set PLAYWRIGHT_MODULE and CHROME_PATH for other installations. The check runs offline in about 45 seconds. It opens one page at a time, takes no screenshots, stops itself after 150 seconds, and confirms that its browser has closed. It covers:

- **Swipes, 390 × 840 and 320 × 680.** Real touches through Chrome, in every direction and mode. Scrolling, selection, typing, the slider and the panel header are left alone.
- **Sideways phones, 844 × 390 and 956 × 440.** Both themes. Swipes, safe areas, the panel beside the note, no move button, and turning the phone with the panel open.
- **Layout choice.** Eight combinations of window, screen and touch.
- **Desktop, 1260 × 960 and 728 × 780.** The desktop flows from V9, which start dark and finish light. Markup, positions and colours also match V11 for each mode's opening screen and Settings, in both themes.
- **Compact desktop, 728 × 780.** The list above, in both themes.
- **Phone, 390 × 840, 320 × 680 and 844 × 390.** The V11 phone flows, plus playback position after Back.
- **Viewer, 1800 and 390 wide.** Screen sizes, swipe buttons and keyboard.
