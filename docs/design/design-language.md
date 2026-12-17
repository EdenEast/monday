# Ledger: Monday's design language

Ledger treats a meeting as a document you reread. The transcript is the page. Speakers sit in a margin, like names in a play script.

The living reference is the prototype: [prototypes/monday-prototypes.html](prototypes/monday-prototypes.html). Open one screen with `?s=<screen>&m=<theme>`, such as `?s=meeting&m=night` or `?s=meeting&m=sage-dark`. Theme names are the ids from `theme.ts`. `m=light` and `m=dark` still work and open Paper and Night. When this document and the prototype disagree, fix one of them so they match.

## How to use this document

- Read the principles and settled decisions before designing a new screen.
- Take colours, type and sizes from the tokens below, not from screenshots.
- Add a screen to the prototype before building it in the app.
- Record new decisions in "Settled decisions" so they are not reopened.

## Principles

1. **Reading comes first.** Many users are dyslexic. Long transcripts must be calm to read: one text edge, generous line height, short line length.
2. **The page is quiet; state is loud.** Normal screens use paper and ink. Recording is the one thing that is never subtle.
3. **Colour means a person or a state.** Each speaker has one colour. Red means recording. The accent (ink blue in Paper) means "this is the action" or "this is playing". Nothing is coloured for decoration.
4. **Words over symbols.** Every state has a word next to it: "Recording", "Paused", "Others". Icons support words; they never replace them.
5. **Say only what helps.** No reassurance or filler copy. If a sentence would not change what the user does, cut it.

## Settled decisions

These were decided after seeing earlier versions. Do not reopen them without new evidence.

- **No who-spoke-when timeline.** It was too cluttered.
- **No talk-time bars**, on library rows or in the Speakers panel. Talk time is plain text, such as "7 min".
- **No speaker shapes or icons.** Speakers are told apart by name, plus their colour on the name and margin rule.
- **No reassurance copy**, such as "Everything stays on this computer".
- **Remote voices show as "Others"** with a dashed grey rule until speakers are identified. Monday only identifies speakers after the recording ends.
- **Filled red means recording now, and nothing else.** The idle Record button is outlined with a red dot. "Start recording" on Home is ink blue with a red dot.
- **Times are durations in h:mm:ss everywhere**, such as `0:15:03`, so they never look like a clock time. The only clock times are start times, such as "Started at 11:20".
- **Sentence case for all labels.** No all-caps headings.
- **A theme is a full set of colour tokens.** Users pick one light and one dark theme. Built-in themes cannot be edited; duplicate one to change it.
- **New built-in themes come as a light and a dark version** with one name, so a user can switch both at once.
- **Theme checks warn but never block saving.** A user may choose colours that fail; the editor says why and offers a fix.
- **Calendar tab is hidden when no source is configured.** When a calendar is configured on desktop, it appears between Meetings and Dictation, alongside Today's schedule on Home and the Up next popover in the top bar.
- **Calendar times and states (#33).** Calendar views may show start–end clock time ranges (keeping `h:mm:ss` durations inside the detail card only so two colon-heavy numbers do not sit side by side). Use `--ok` for Recorded, `--ctl` for functional Week and Month grid borders (3:1+ contrast), and `--shadow` for the floating Up next popover. At narrow desktop widths (1040px and below), compact Month chips hide time and status-word prefixes and use distinct shapes (filled dot for Recording, diamond for Now, checkmark for Recorded, dashed border for Ended) with full text in tooltips, accessible names, and the Side panel. Day view shows inline row actions only for Recording and Recorded events.

## Surfaces

Panels are separate surfaces so the eye can tell them apart.

- **Paper** (`--bg2`): the transcript and anything you read. The lightest surface.
- **Desk** (`--desk`): the top bar and the library. The darkest surface in both themes.
- **Side** (`--side`): the right panel (Notes, Speakers, recording sources). Between paper and desk.
- **Sunk** (`--sunk`): wells inside a surface, such as tracks.

A thing that needs attention inside a side panel moves onto paper. Example: the speaker still to be named.

Surfaces are separated by a 1px `--ln` border. No shadows inside the app, except floating buttons.

## Colour tokens

Every colour comes from the active theme. In the prototype the themes live in `THEMES` in the script, and the bench's Theme buttons switch between them. Screens must use tokens only, never raw colours, or they will break in other themes.

Built-in themes:

- **Paper** (light, the default).
- **Night** (dark, the default).
- **Sage** (light and dark): built from the app icon. Soft green paper, a forest-green accent in light and the icon lime in dark.
- **Sepia** (light and dark): cream paper and brown ink with a teal accent, for calmer long reading.
- **High contrast** (light and dark): pure white and pure black with stronger text and lines, for bright rooms and low vision.

Paper and Night are one theme each. The newer built-in themes each come as a light and a dark version with the same name, so they appear in both lists in Appearance.

The prototype also has **Evening**, an example of a theme a user made from Night.

Paper:

```css
--bg2:#fdfcf9; --desk:#ebe8e0; --side:#f2f0ea; --sunk:#ebe8e0;
--t:#1b1a17;   --t2:#5b574e;   --ln:#c9c4b8;   --ctl:#8a857a;
--ac:#2b4c7e;  --aci:#fff;     --acs:#e3e8f0;
--rec:#b8321f; --reci:#fff;    --ok:#2b6142;   --unk:#7a766c;
--sp0:#4f5e00; --sp1:#8a4b12;  --sp2:#634596;  --sp3:#a3243f;
--sp4:#185e58; --sp5:#2d6a3e;
```

Night:

```css
--bg2:#1f1e1b; --desk:#121110; --side:#1a1917; --sunk:#2c2a26;
--t:#ece8df;   --t2:#aaa69a;   --ln:#3d3a34;   --ctl:#77736a;
--ac:#9db7e0;  --aci:#181715;  --acs:#26303f;
--rec:#f07d65; --reci:#181715; --ok:#8cc9a4;   --unk:#8f8a7e;
--sp0:#c5dc6c; --sp1:#e5b47c;  --sp2:#c3a8ef;  --sp3:#e59ab4;
--sp4:#7fd1c8; --sp5:#96d4a3;
```

Sage (light):

```css
--bg2:#fafbf7; --desk:#e3e8df; --side:#eff2eb; --sunk:#e3e8df;
--t:#18201b; --t2:#4f5a52; --ln:#c2cbbf; --ctl:#7a8279;
--ac:#2b5c48; --aci:#ffffff; --acs:#dfeae1;
--rec:#b8321f; --reci:#ffffff; --ok:#386d05; --unk:#717a73;
--sp0:#1f5575; --sp1:#8a4b12; --sp2:#634596; --sp3:#a3243f;
--sp4:#6b5d00; --sp5:#7d3a72;
```

Sage (dark):

```css
--bg2:#1b211e; --desk:#111513; --side:#171c19; --sunk:#292f2c;
--t:#e6ece4; --t2:#a7b1a8; --ln:#36403a; --ctl:#666f69;
--ac:#d4ec7a; --aci:#181715; --acs:#2a3527;
--rec:#f07d65; --reci:#181715; --ok:#8cc9a4; --unk:#8b948c;
--sp0:#9fc3f0; --sp1:#e5b47c; --sp2:#c3a8ef; --sp3:#e59ab4;
--sp4:#7fd1c8; --sp5:#e8a0e0;
```

Sepia (light):

```css
--bg2:#f8f1e3; --desk:#e8dcc5; --side:#f0e7d5; --sunk:#e8dcc5;
--t:#2a2118; --t2:#5f5447; --ln:#cdbfa6; --ctl:#847866;
--ac:#1d5f6b; --aci:#ffffff; --acs:#dfe5da;
--rec:#b2301c; --reci:#ffffff; --ok:#2b6142; --unk:#7e7366;
--sp0:#4f5e00; --sp1:#8a4b12; --sp2:#634596; --sp3:#a3243f;
--sp4:#1f4f8a; --sp5:#2d6a3e;
```

Sepia (dark):

```css
--bg2:#231d17; --desk:#17130f; --side:#1d1813; --sunk:#312b24;
--t:#eee2cc; --t2:#b3a58e; --ln:#40372c; --ctl:#746a5c;
--ac:#7cc7cf; --aci:#181715; --acs:#2b3230;
--rec:#f07d65; --reci:#181715; --ok:#8cc9a4; --unk:#968a76;
--sp0:#c5dc6c; --sp1:#e5b47c; --sp2:#c3a8ef; --sp3:#e59ab4;
--sp4:#9fc3f0; --sp5:#96d4a3;
```

High contrast (light):

```css
--bg2:#ffffff; --desk:#e6e6e6; --side:#f2f2f2; --sunk:#e6e6e6;
--t:#000000; --t2:#333333; --ln:#8a8a8a; --ctl:#808080;
--ac:#0037a8; --aci:#ffffff; --acs:#dbe6ff;
--rec:#b00020; --reci:#ffffff; --ok:#2b6142; --unk:#5c5c5c;
--sp0:#3d4800; --sp1:#7a3d00; --sp2:#55308a; --sp3:#8f1035;
--sp4:#0d4f4a; --sp5:#1f5a2e;
```

High contrast (dark):

```css
--bg2:#0a0a0a; --desk:#000000; --side:#121212; --sunk:#1b1b1b;
--t:#ffffff; --t2:#d0d0d0; --ln:#5a5a5a; --ctl:#5e5e5e;
--ac:#9cc0ff; --aci:#181715; --acs:#1c2a4a;
--rec:#ff8a75; --reci:#181715; --ok:#8cc9a4; --unk:#a8a8a8;
--sp0:#d8ef7a; --sp1:#ffc48a; --sp2:#d4bcff; --sp3:#ffadc8;
--sp4:#8ce6dc; --sp5:#a8e8b5;
```

What each token is for:

- `--t`, `--t2`: main and secondary text.
- `--ln`: borders and dividers.
- `--ctl`: control borders. Exactly 3:1 on desk in light; do not make it lighter.
- `--ac`, `--aci`: the accent (ink blue) and text on it. Primary buttons, links, the play button, progress.
- `--acs`: the reading band behind the playing line.
- `--rec`, `--reci`: recording red and text on it. Only for "recording now" and the red dot on record buttons.
- `--ok`: "Ready" and fresh "words now" status.
- `--unk`: the dashed rule for "Others". It is a rule colour only; it is just under 4.5:1 on paper, so never use it for text.
- `--sp0` to `--sp5`: speaker colours. `--sp0` is always "You".

Contrast: every text pair passes WCAG AA in every built-in theme, including speaker colours on the reading band. Re-check any new pair before using it. The theme editor runs the same checks as the user edits.

### Speaker colours

- A speaker's colour appears in two places only: their name, and their 3px margin rule.
- Speaker text itself is always `--t`. Never colour the words people said.
- Assign colours in order of first speaking, starting with `--sp0` for You.
- With more than six speakers, reuse colours from the start. The name is always shown, so a repeated colour is never the only cue.
- A speaker colour must not sit close to `--ac` or `--rec`, or to another speaker. In Paper, a blue speaker looked like keyboard focus, which is why Lena moved to green. A theme with an amber accent can use blue for a speaker instead.

## Typography

- **Titles:** Newsreader, 600. Meeting title 28px (24px on phone). Panel headings 18px. Section headings in notes 17px.
- **UI:** Inter. 14px body, 500 for buttons and tabs, 600 for names and labels. Secondary text 12 to 13px in `--t2`.
- **Reading:** Inter 16px, line height 1.7, max width 64 characters. Paragraphs within one turn are separated by 0.7em.
- **Numbers:** use tabular figures (`font-variant-numeric: tabular-nums`) for all times.
- No all caps. No letter-spacing on labels.

## The transcript line

The transcript line is the heart of Ledger.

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

- A 4px solid `--rec` rule along the top bar (desktop) or under the phone top bar.
- A filled red status badge with a dot and a word: "Recording · 0:12:04".
- The library shows the meeting under "Now" with the same badge.
- Pause and Stop are outlined buttons. On the phone they are full-width and 44px tall.

### Paused

- A dashed `--t2` stripe replaces the red rule.
- An outlined badge: "❚❚ Paused · 0:12:04".
- Resume becomes the primary (filled blue) button, with ▶.

### Processing

- A progress box above the transcript: "Finding who said what", a percentage, time left, and "You can read now".
- All remote voices stay "Others" until it finishes.
- Notes say "Notes are written after speakers are found." This sentence is the same everywhere.

### Scrolled away from playback

- When the reader scrolls away from the playing line, a button appears: "↓ Back to playback · Priya Shah, 0:15:03".
- It is primary blue. On desktop it floats above the player. On the phone it sits in its own strip above the player, so it never covers text.
- It returns to the playing line without moving playback.

### Idle

- No status badge. The Record button is outlined with a red dot and its shortcut.
- On Home, the top-bar Record button is hidden because "Start recording" is on the page.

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

- On the desk surface. Search, tag chips, then meetings grouped by day.
- Each row: title (600) and one muted line ("10:00 · 41 min · 6 people · #android").
- The selected row has a 3px `--ac` left rule and a paper background.

### Notes panel

- Summary, Decisions, Actions, each with a serif heading.
- Action owners are coloured with their speaker colour. Due dates never wrap.

### Speakers panel

The Speakers panel helps the user name voices with evidence.

- Width 400px on desktop while open. Full width on the phone's Speakers tab.
- One section per speaker, with a 3px left rule in their colour.
- **Order is fixed:** the speaker still to be named first, then by first time speaking. Opening a section never moves it.
- **Speaker to name:** on paper, open. "Who is this?", a name field and Done. A "Same person as…" link to merge speakers. Three examples, then "Show 3 more examples".
- **Examples:** a 44px play button, the quoted words in the reading font, and "0:15:19 · Show in transcript". Pick examples from different parts and topics of the meeting.
- **Playing an example:** plays only that clip and pauses the meeting. Shows "Playing 0:02 of 0:04" and a 2px progress line.
- **Show in transcript:** rings the line in the transcript. Playback does not move. On the phone it switches to the Transcript tab, with a strip holding the clip's pause button, "Example 0:02 of 0:04" and "← Speaker 6".
- **Named speakers:** collapsed to name, minutes and a chevron. The whole header opens the section. Rename and "Show 3 more examples" sit at the foot of an open section, never inside the header.
- **After Done:** the name changes everywhere. The section shows "Speaker 6 is now Lena Ito. Undo". It stays on top until the panel is next opened, then takes its place in order.
- **On the desktop,** an open named section ends with "Meetings labelled Lena Ito (4)", which opens her People page.

### People

The People area shows every meeting where a speaker was given a name. The rules are in `prototypes/people-prototypes.html`.

- Desk list of names on the left, each with "6 meetings · last today", and a footer leading to speakers still to name.
- The person's page: a serif name, "N meetings labelled X", search, and "Show what came before".
- Meetings newest first, under month headings. Each row is the title and one muted line ("Today, 10:00 · spoke 7 min · 6 lines"). An open row shows 3 lines, then 10 more at a time.
- Their lines use one rule colour, `--sp1`, with a fixed 76px margin holding only the time.
- "Actions that mention Priya" sits on the side surface at 1100px and wider. Narrower, "Show actions (N)" opens it over the meetings, with a border and no shadow.

### Phone tabs

- Playback: Transcript, Notes, Speakers.
- Recording and paused: Transcript and Sources, because speakers are not known yet.
- Stroke icons above the label. The active tab has a 2px `--ac` top border.

### Settings dialog

- A large dialog over the app: a nav list on the side surface, the page on paper.
- Nav order: Recording, Models, Dictation, Words, Meeting notes, Templates, Appearance, Reading, Shortcuts, Storage. This matches the app, with Appearance added next to Reading.
- The active nav item uses the same style as the active top tab.

### Appearance page

- **Mode:** Match system, Light or Dark. Match system uses the light theme by day and the dark theme when the system turns dark.
- **Light theme** and **Dark theme** groups. Each theme is a card with a small picture of the theme: the desk bar, three turns with one playing, and the player.
- The chosen card has a 2px accent outline and a filled radio. Picking applies at once, like Reading. There is no Save.
- Built-in cards have Duplicate. A user's own theme has Edit and says which theme it came from.
- "+ New light theme" and "+ New dark theme" start as a copy of the chosen theme in that group.
- "Import a theme file" reads a theme someone exported.
- On a phone, the same groups show as a list with 72px rows and the radio on the right.

### Theme editor

- Takes the whole settings dialog. The header has "‹ Appearance", the title, Export file, Cancel and Save theme.
- Left: the name, then the colours in four groups. Surfaces: paper, desk, side, reading band. Text: text, secondary text, lines. Actions: accent, recording. Speakers: You and Speakers 2 to 6.
- Each colour row has a swatch, a name, what it is for, and its hex value. Picking a row opens a colour picker under it, with a hex field.
- Control borders, text on buttons, "Others" and "Ready" colours are worked out from the main colours, so users do not have to set them.
- Right: a live preview of a real screen that uses every colour, with a recording running and a line playing.
- **Checks** sit at the top of the colours, and a short warning also sits on the failing row:
  - Text, secondary text, the accent and each speaker need 4.5:1 on paper, desk, side and the reading band.
  - A speaker must not look like the accent, the recording red, or another speaker.
  - Each warning offers a fix as "Use #C57F9A". Contrast fixes move the colour toward the text colour. Look-alike fixes pick the most distinct colour from the speaker and accent colours of all known themes.
- Delete is in the editor for the user's own themes.

### Dictation pill

- A dark floating pill near the bottom of the screen, 44px tall.
- States: "Listening 0:00:04", "Writing it down…", "✓ Pasted into Mail".

## Copy

- Plain words, short sentences, sentence case.
- Name states with one word: Recording, Paused, Others, Ready.
- Use "…" (one character), not three full stops.
- Write sources as what they are: "You · mic", "5 others · computer audio".
- Source freshness is factual: "words 6s ago", "words now". Monday has no live audio levels, so never show a level meter.

## Accessibility

- WCAG AA for all text in both themes. 3:1 for control borders and rules.
- 44px touch targets on the phone, including links. Keep the tap area with padding and a matching negative margin, so it does not add space.
- Respect `prefers-reduced-motion`. The only motion is the blinking text caret.
- Never rely on colour alone. Every speaker colour sits next to a name; every state has a word.

## Engine facts the design depends on

- Two audio tracks: microphone ("You") and computer audio ("Others").
- Speakers on computer audio are only identified after recording ends.
- Words have their own timestamps, so any line or quote can link to its exact moment.
- There are no live audio levels.

## Not designed yet

- Settings pages other than Appearance.
- The theme editor on a phone.
- Deleting a theme that is in use, and what Match system shows when a theme file is missing.
- Search results.
- The phone Meetings list while a recording runs.
- Errors, such as a missing microphone or a failed processing run.
- Merging speakers after "Same person as…".

## Review history

Three AI reviewers (Claude Opus, GPT Sol, Gemini Neon) scored each round out of 10.

- Language choice: Ledger won over two other directions.
- Main screens, final round: 8.5, 8.5, 9.
- Speakers redesign, final round: 9, 8.5, 9.
