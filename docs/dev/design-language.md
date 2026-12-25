# Stenna's design language

Stenna treats a meeting as a note you reread. The note is the page. The transcript and the speakers support it from the side, with each speaker's name beside their words, like a play script.

This document is the reference for the approved shell, colour schemes, panels, note typography and responsive phone layout.

## How to use this document

- Read the principles and settled decisions before designing a new screen.
- Take colours, type and sizes from the tokens below, not from screenshots.
- Follow the layout and interaction rules here when building a new screen.
- Record new decisions in "Settled decisions" so they are not reopened.

## Principles

1. **Notes and reading come first.** Many users are dyslexic. Long transcripts must be calm to read: one text edge, generous line height, short line length.
2. **The page is quiet; state is loud.** Normal screens use paper and ink. Recording is the one thing that is never subtle.
3. **Colour means a person or a state.** Each speaker has one colour. Red means recording. The accent (violet in Neutral) means "this is the action" or "this is playing". Nothing is coloured for decoration.
4. **Words over symbols.** Every state has a word next to it: "Recording", "Paused", "Others". Icons support words; they never replace them.
5. **Say only what helps.** No reassurance or filler copy. If a sentence would not change what the user does, cut it.

## Settled decisions

These were decided after seeing earlier versions. Do not reopen them without new evidence.

- **No who-spoke-when timeline.** It was too cluttered.
- **No talk-time bars**, on library rows or in the Speakers panel. Talk time is plain text, such as "7 min".
- **No speaker shapes or icons.** Speakers are told apart by name, plus their colour on the name and margin rule.
- **No reassurance copy**, such as "Everything stays on this computer".
- **Remote voices show as "Others"** with a dashed grey rule until speakers are identified. Stenna only identifies speakers after the recording ends.
- **Filled red means recording now, and nothing else.** The idle Record button is outlined with a red dot. "Start recording" on a new meeting is the accent colour with a red dot.
- **Times are durations in h:mm:ss everywhere**, such as `0:15:03`, so they never look like a clock time. The only clock times are start times, such as "Started at 11:20".
- **Sentence case for all labels.** No all-caps headings.
- **Themes work as they do in Obsidian.** This replaces the earlier rule of two colour schemes only. Light, Dark or Match system stays the first choice, and Default stays the look Stenna is designed in. A theme is a stylesheet with a light and a dark version. Stenna comes with its own themes, well-known palettes and the colour schemes of the Chroma theme for Obsidian, and the user's own are files in a folder. There is no theme editor and no online catalogue. A built-in theme is added to the list in Settings, and **Make a copy to edit** makes it a file. The list starts with Default only, so it stays short.
- **Reading settings win over themes.** A theme sets the interface's font, and never the reading font, size, spacing or width.
- **Four modes, always in the same place:** Meetings, Dictation, People and Calendar. Each has its own left sidebar, and Dictation never shows the meeting list. Without a calendar, the Calendar mode offers to connect one.
- **Only Transcript and Speakers move.** On a wide window each can sit in the left or right sidebar. The modes, sidebars and note stay put.
- **Typing is never interrupted.** Text boxes for notes and titles stay on the page through mode changes and new data, so the cursor and undo survive.
- **Pause and Stop live in one place**, the recording strip, on every screen.
- **Calendar times and states.** Calendar views may show start–end clock time ranges (keeping `h:mm:ss` durations inside the detail card only so two colon-heavy numbers do not sit side by side). Use `--ok` for Recorded, `--ctl` for functional Week and Month grid borders (3:1+ contrast), and `--shadow` for the floating Up next popover. At narrow desktop widths (1040px and below), compact Month chips hide time and status-word prefixes and use distinct shapes (filled dot for Recording, diamond for Now, checkmark for Recorded, dashed border for Ended) with full text in tooltips, accessible names, and the Side panel. Day view shows inline row actions only for Recording and Recorded events.

## Surfaces

Panels are separate surfaces so the eye can tell them apart.

- **Paper** (`--bg2`): the transcript and anything you read. The lightest surface.
- **Side** (`--side`): the left sidebars, the Transcript and Speakers panels, and the cards in Settings.
- **Ribbon** (`--rib`): the modes. Worked out from side and lines, so a theme has no variable for it.
- **Desk** (`--desk`): the surface behind table headings. The same as side.
- **Sunk** (`--sunk`): wells inside a surface, such as tracks.

A thing that needs attention inside a side panel moves onto paper. Example: the speaker still to be named.

Surfaces are separated by a 1px `--ln` border. No shadows inside the app, except floating buttons.

## Colour tokens

Screens use Stenna's short tokens only, never raw colours. `crates/stenna/src/styles/tokens.css` takes each one from a public variable, which the theme sets. Default's values, light and dark, are in `crates/stenna/src/themes/default.css`, which lists every public variable.

The public names are a promise to people who write themes, so do not rename one. They follow Obsidian's where it has one:

- `--background-primary` is `--bg2`, `--background-secondary` is `--side`, and `--background-modifier-hover` is `--sunk`.
- `--background-modifier-border` is `--ln`, and `--background-modifier-border-hover` is `--ctl`.
- `--background-modifier-active-hover` is `--acs`.
- `--text-normal` is `--t`, `--text-muted` is `--t2`, and `--text-faint` is `--unk`.
- `--text-accent` is `--ac`. `--interactive-accent`, its `-hover`, and `--text-on-accent` are the filled buttons.
- `--text-success` is `--ok`, and `--text-warning` is `--wait`.
- `--recording` is `--rec`, and `--speaker-1` to `--speaker-6` are `--sp0` to `--sp5`. Obsidian has no such colours.
- `--font-interface` and `--radius-control` are the interface's font and the corners of controls.

`--aci` and `--reci`, the text on `--ac` and `--rec`, are the paper colour. Those colours must read on paper, so paper reads on them.

What each token is for:

- `--t`, `--t2`: main and secondary text.
- `--ln`: borders and dividers.
- `--ctl`: control borders. At least 3:1 on paper and side; do not make it lighter.
- `--ac`, `--aci`: the accent and text on it. Primary buttons, links, the play button, progress.
- `--acs`: the reading band behind the playing line.
- `--rec`, `--reci`: recording red and text on it. Only for "recording now" and the red dot on record buttons.
- `--ok`: "Ready" and fresh "words now" status.
- `--unk`: the dashed rule for "Others". It is a rule colour only; it is just under 4.5:1 on paper, so never use it for text.
- `--sp0` to `--sp5`: speaker colours. `--sp0` is always "You".

Contrast: every text pair passes WCAG AA in every built-in theme, including speaker colours on the reading band. Re-check any new pair before using it. `npm run test:themes` measures them in the app, for every built-in theme. The colours of well-known palettes are darkened or lightened until they pass. For the user's own CSS, Appearance says when the main text, quiet text or links are too faint.

### Speaker colours

- A speaker's colour appears in two places only: their name, and their 3px margin rule.
- Speaker text itself is always `--t`. Never colour the words people said.
- Assign colours in order of first speaking, starting with `--sp0` for You.
- With more than six speakers, reuse colours from the start. The name is always shown, so a repeated colour is never the only cue.
- A speaker colour must not sit close to `--ac` or `--rec`, or to another speaker. In Paper, a blue speaker looked like keyboard focus, which is why Lena moved to green. A theme with an amber accent can use blue for a speaker instead.

## Typography

- **Titles:** Inter, 600. Meeting title 30px (26px on phone). Section headings in notes 19px. Sidebar headings 15px.
- **UI:** Inter. 14px body, 500 for buttons and tabs, 600 for names and labels. Secondary text 12 to 13px in `--t2`.
- **Reading:** Inter 16px, line height 1.7, max width 64 characters. Paragraphs within one turn are separated by 0.7em.
- **Numbers:** use tabular figures (`font-variant-numeric: tabular-nums`) for all times.
- No all caps. No letter-spacing on labels.

## Layout

The window's size picks one of three layouts (`shell.tsx`).

### Wide, from 950px

- A 48px ribbon on the far left: the left sidebar's button at the top, then the modes. Settings and the logo are at the bottom, with the logo last.
- Then the mode's left sidebar, the main area, and in Meetings the right sidebar. Both sidebars can be hidden, and the right one resized.
- Transcript and Speakers share the right sidebar as tabs. Drag a panel's header to the other half of the window, or use "Move Transcript", to put it under the mode's list on the left. "Reset panels" undoes it.

### Compact, under 950px

- The ribbon stays. One area shows at a time, chosen in the bar above it: Meetings, Note, Transcript, Speakers.

### Phone, up to 660px wide, or held sideways

- The modes are along the bottom, with a word under each icon.
- The left sidebar is a drawer. Swipe right or use its button to open it. Settings are in its heading.
- The transcript is a drawer from the right. Swipe left or use its button. "Show below the note" puts it under the note instead, which stays usable.
- Swipes leave scrolling, selected text, sliders and text boxes alone. Every swipe also has a button.
- Back, and Escape, close one thing at a time, then return to where a link was followed from.
- While someone types, a formatting bar takes the place of the modes.
- Held sideways, the transcript opens beside the note.

## The transcript line

In a panel narrower than 520px the line uses the phone layout below.

### Desktop

- Two columns: a 132px margin and the text, with an 18px gap.
- The margin holds the speaker's name (13px, 600, their colour) above the time (12px, `--t2`), right-aligned.
- A 3px rule in the speaker's colour runs down the right edge of the margin.
- The text column never moves, so the reading edge stays fixed.
- A long turn is split into paragraphs under one name and one rule.

### Phone

- One column. The name and time sit on one line above the text.
- The 3px rule moves to the left of the whole turn.
- Turns are separated by 8px so rules do not join.

### Line states

- **Playing:** a reading band (`--acs`) behind the line. The band extends 6px past the line on desktop.
- **Others:** name reads "Others", rule is dashed `--unk`.
- **Live partial line:** ends with "…" and a text caret.
- **Opened from Speakers ("Show in transcript"):** a 2px outline in the speaker's colour, 6px outside the line (4px on phone). It keeps its normal rule. If it is also the playing line, it keeps the band too.

## States

### Recording

Recording must be impossible to miss.

- A red-tinted strip above every mode, with the meeting's title, Pause and Stop. On a phone it also stays above drawers and Settings.
- A filled red status badge with a dot and a word: "Recording · 0:12:04".
- The library shows the meeting under "Now" with the same badge.
- Pause and Stop are outlined buttons. On the phone they are 44px tall.
- Under the live note: what is recorded, the switch for recording dictation, off by default, and what happens to the notes.

### Paused

- The strip turns grey.
- An outlined badge: "❚❚ Paused · 0:12:04".
- Resume becomes the primary (filled blue) button, with ▶.

### Processing

- A progress box at the top of the note: "Finding who said what", a percentage, time left, and "You can read now".
- All remote voices stay "Others" until it finishes.
- Notes say "Notes are written after speakers are found." This sentence is the same everywhere.

### Scrolled away from playback

- When the reader scrolls away from the playing line, a button appears: "↓ Back to playback · Priya Shah, 0:15:03".
- It is primary. On desktop it floats above the player. On the phone it sits in its own strip above the player, so it never covers text.
- It returns to the playing line without moving playback.

### Idle

- No status badge. The Record button is outlined with a red dot and its shortcut.
- On a new meeting, the Record button above is hidden because "Start recording" is on the page.

## Components

### Buttons

- **Primary:** filled `--ac`. One per area, for the main action.
- **Secondary:** paper background, 1px `--ctl` border.
- Height 36px on desktop, 44px on the phone. Corner radius 4px.
- The round 44px play button in the player is always filled.
- **Only one filled playback control on screen.** When an example clip plays while the meeting player is visible, the clip's button is outlined.

### Status badge

- A pill, 30px tall (26px on phone), with a word and a duration.
- Filled red only for recording. Outlined for paused.

### Player

- Play button, current time, seek bar, total time, speed.
- When paused because another clip is playing, the time reads "Paused at 0:15:03".
- On the phone, the seek bar has its own full-width row with a 44px touch area.

### Library

- On the side surface. "New" prepares a meeting. Then search, tag chips, then meetings grouped by day.
- Each row: title (600) and one muted line ("10:00 · 41 min · 6 people · #android").
- The selected row has a 3px `--ac` left rule on the reading band colour.

### The note

- The title and "My notes" are text boxes that look like the page. They save as you type.
- Written notes use the same Markdown live preview as "My notes", read-only. Each section the template declares has a heading, except a first "Summary", which the panel already names. Items are bullets. Tasks show as checkboxes that cannot be ticked here, because Stenna does not store whether one is done; Obsidian does. Each item links to its lines in the transcript.
- Owners are coloured with their speaker colour. Due dates never wrap.
- The written notes and "My notes" are separate. Writing notes again never touches "My notes".

### A new meeting

- A title, notes to bring, "Start recording", what is left of today, and what will be recorded.
- It is a draft on this device. Starting a recording moves it into the meeting.

### Speakers panel

The Speakers panel helps the user name voices with evidence.

- It shares its sidebar with the transcript, and is a drawer on the phone.
- One section per speaker, with a 3px left rule in their colour.
- **Order is fixed:** the speaker still to be named first, then by first time speaking. Opening a section never moves it.
- **Speaker to name:** on paper, open. "Who is this?", a name field and Done. A "Same person as…" link to merge speakers. Three examples, then "Show 3 more examples".
- **Examples:** a 44px play button, the quoted words in the reading font, and "0:15:19 · Show in transcript". Pick examples from different parts and topics of the meeting.
- **Playing an example:** plays only that clip and pauses the meeting. Shows "Playing 0:02 of 0:04" and a 2px progress line.
- **Show in transcript:** rings the line in the transcript. Playback does not move. On the phone it switches to the transcript, with a strip holding the clip's pause button, "Example 0:02 of 0:04" and "← Speaker 6".
- **Named speakers:** collapsed to name, minutes and a chevron. The whole header opens the section. Rename and "Show 3 more examples" sit at the foot of an open section, never inside the header.
- **After Done:** the name changes everywhere. The section shows "Speaker 6 is now Lena Ito. Undo". It stays on top until the panel is next opened, then takes its place in order.
- **On the desktop,** an open named section ends with "Meetings labelled Lena Ito (4)", which opens her People page.

### People

The People area shows every meeting where a speaker was given a name. Names match ignoring case and extra spaces; a label alone does not establish a shared identity.

- List of names in the left sidebar, each with "6 meetings · last today", and a footer leading to speakers still to name.
- The person's page: their name, "N meetings labelled X", search, and "Show what came before".
- Meetings newest first, under month headings. Each row is the title and one muted line ("Today, 10:00 · spoke 7 min · 6 lines"). An open row shows 3 lines, then 10 more at a time.
- Their lines use one rule colour, `--sp1`, with a fixed 76px margin holding only the time.
- "Actions that mention Priya" sits on the side surface at 1100px and wider. Narrower, "Show actions (N)" opens it over the meetings, with a border and no shadow.

### Settings

- A large dialog: search and categories on the side surface, the chosen category's options on paper.
- Groups: Personal (Appearance, Reading), Capture & notes (Recording, Dictation, Meeting notes), Connections (Calendar, Obsidian), Tools (Models, Providers, Words, Templates, Shortcuts, Storage).
- Search finds single options too, and says which ones matched under the category.
- Options that follow each other share one card.
- On a phone it fills the screen: the categories, then one category, with "Settings", Back, Escape or a swipe right to return.

### Appearance page

- **Light or dark:** Match system, Dark, or Light. Picking applies at once.
- **Light theme** and **Dark theme:** two lists, so light and dark can use different themes. Each offers only the themes with a version for it. **Browse** shows every theme with a small picture of Stenna in its colours. Each card has the theme's name, then a row with the modes it has, Dark and Light together on the left. They stay apart from the list button so they do not read as part of it. A theme's own page shows both versions, and **Use this theme** sets it for each version it has. On a desktop, **Make a copy to edit** writes it to the themes folder.
- **Accent colour:** the theme's until the user picks one, which then goes on top of every theme.
- **A theme that cannot show** stays chosen, and Stenna shows Default. A note says why: its files are missing, its `theme.css` is empty, or it has no version for light or dark.
- **CSS snippets:** a switch for each file in the snippets folder, with the file's first comment as its description. A phone has no snippets or folders.
- **Reset appearance** is in the tray menu, because the user's CSS can hide anything in the window.
- **Colour speaker names:** On by default. Colours speaker names only (not timestamps, quotes, rules, or body text) in the transcript, note citations, and Speakers panel using `--sp0`–`--sp5`, keeping unknown speakers neutral. Turning it off reverts speaker names to neutral text immediately and persists across restarts and theme changes.
- Reading typography (font, text size, line spacing, and line width) stays independent under Reading.

### Dictation pill

- A dark floating pill near the bottom of the screen, 56px tall and fully rounded, with the state's icon in a tinted circle.
- The circle is rose while listening, violet while working, green when done, and amber for a problem.
- States are the real ones, such as "Listening 0:00:04", "Writing it down…" and "Paste sent · 12 words". Stenna cannot know that a paste arrived, so it does not say so.
- While listening, the pill has a button with the dictation mode's name. It, or the change-mode key, opens the list of modes. The list opens away from the screen's edge, so the pill never moves.
- The list says why a mode is in use: "Picked for Slack", "Just this time", "Stays for Slack" or "Used everywhere else". A cloud marks a mode that sends words away.
- When a mode's language model cannot write the words, the pill says "Pasted as you said it".

### Dictation modes

- The list and the editor are on the Dictation page, not in Settings. Settings keeps what all modes share.
- The editor has no Save button. Each choice is saved at once, and typing when it pauses.
- The editor shows no example of the result, because a model's words cannot be promised. **Write again as…** tries a mode on something the user really said.
- One picker chooses what runs a language model, on the left, and the model, on the right. A provider that is not ready stays in the list, with the reason and the way to fix it.

## Copy

- Plain words, short sentences, sentence case.
- Name states with one word: Recording, Paused, Others, Ready.
- Use "…" (one character), not three full stops.
- Write sources as what they are: "You · mic", "5 others · computer audio".
- Source freshness is factual: "words 6s ago", "words now". Stenna has no live audio levels, so never show a level meter.

## Accessibility

- WCAG AA for all text in both themes. 3:1 for control borders and rules.
- 44px touch targets on the phone, including links. Keep the tap area with padding and a matching negative margin, so it does not add space.
- Respect `prefers-reduced-motion`. The only motion is the blinking text caret, sliding drawers and the dictation pill.
- Never rely on colour alone. Every speaker colour sits next to a name; every state has a word.

## Engine facts the design depends on

- Two audio tracks: microphone ("You") and computer audio ("Others").
- Speakers on computer audio are only identified after recording ends.
- Words have their own timestamps, so any line or quote can link to its exact moment.
- There are no live audio levels.

## Not designed yet

- Errors, such as a missing microphone or a failed processing run.
- Merging speakers after "Same person as…".
