# Obsidian meeting notes

## Intent

The user keeps their notes in Obsidian and records meetings with Monday. Today Monday can only drop a flat Markdown copy of a meeting into a folder (the export folder, D20). This feature makes each meeting **one note in the user's Obsidian vault**: they prep it before the meeting, type their own notes in it during the meeting, and Monday adds its summary, action items and transcript to the same note afterwards, linked to the people in the meeting and to the day.

The user writes in Obsidian, not in Monday, "because I would already have information there." Monday is the recorder and summarizer; Obsidian is where the meeting lives.

## Success

- From today's schedule in Monday, the user clicks **Prep note** on a calendar event and a note appears in their vault, in their chosen folder, named by their chosen pattern, created from their chosen template.
- They record that meeting. When notes are ready, Monday's block appears at the bottom of **that same note**, even if they renamed or moved it in the meantime.
- With the auto setting on, starting a recording that has no note yet creates one straight away, so they can type in it during the meeting.
- **Send to Obsidian** on any meeting (including older ones) creates or updates its note.
- Nothing the user typed outside Monday's block is ever lost or changed by Monday, including while they are typing in it as Monday writes.
- Monday's block has: the summary, decisions, action items as Obsidian tasks (`- [ ]`), and the full transcript in a collapsed callout.
- Speaker names and calendar attendees appear as `[[Name]]` links. A property on the note links to that day's daily note.
- Regenerating notes replaces only Monday's block, and tasks the user has ticked stay ticked.
- If the Obsidian CLI is missing or turned off, Monday shows a problem that says how to turn it on, and the meeting itself is unaffected.

## Scope

In the order the user meets it:

1. **Settings, Obsidian section.** Vault name (empty means the active vault), folder inside the vault (default `calendar/meetings`), note name pattern (default the same as **Save…** today, e.g. `2026-12-18 1400 Standup`), one template picked from the vault's own templates (listed through the CLI), and a toggle: create the note automatically when recording starts.
2. **Prep note** button on each event in today's schedule. Creates the note from the template, adds Monday's properties (date link, attendees, hidden Monday id, calendar event id), and an empty place for the user's notes if the template has none.
3. **Auto-create at recording start** (when the toggle is on and no note exists for this meeting or its calendar event).
4. **Send to Obsidian** button on a meeting, for any meeting without auto-creation.
5. **Monday's block.** When the meeting's notes are written (and when it becomes `Ready`, matching the export folder's timing), Monday writes its block with one in-Obsidian step ("look first, then add or swap"): if this recording's block is in the note, it is replaced, keeping ticked tasks; if not, it is added at the bottom. The same step serves the first write and every regenerate.
6. **Finding the note.** By the calendar event (a recording matched to an event uses that event's note) or by Monday's hidden id in the note, so renames and moves inside the vault do not break the link.

## Not doing

- **Taking notes inside Monday.** The user writes in Obsidian.
- **Android.** The CLI is desktop only, and Android file access needs separate work.
- **Auto-creating prep notes for every calendar event.** The user picks which meetings get a prep note.
- **Editing the daily note.** The meeting note links to the day with a property; Obsidian backlinks show it there.
- **Merging several recordings of one meeting into one summary.** Each recording gets its own block instead.
- **Syncing back from Obsidian to Monday**, except reading ticked tasks so a rewrite keeps them.
- **Writing raw files into the vault.** Everything goes through the CLI (see Decisions).
- **Anti-goal:** any write that loses or changes text the user typed outside Monday's block. That counts as failure even if everything else works.
- **Anti-goal:** duplicate notes for one meeting (for example a prep note and a second auto-created note for the same event).

## Decisions

- One note per meeting, the user's writing and Monday's output together: the user prefers writing in Obsidian, where their other information already is.
- Talk to Obsidian only through the official Obsidian CLI (`obsidian`, installer 1.12.7+), and require it. No raw-file fallback: the CLI writes through the running app, which matters because the user will often be typing in the very note Monday writes to. It also gives templates and the active vault for free. Cost accepted: Obsidian must be running. The spike showed the CLI does not open Obsidian when it is closed (Linux), so Monday handles that itself (next decisions). The regenerate splice uses the CLI's `eval` to run `app.vault.process` inside Obsidian, because a read-then-overwrite loses typing **(my call, forced by the spike)**.
- Obsidian closed, user-initiated actions (Prep note, Send to Obsidian, auto-create at recording start): Monday opens Obsidian (e.g. an `obsidian://` link) and then writes, because the user wants to see the note. The user chose this for auto-create; extending it to the two buttons is **(my call)**.
- Obsidian closed, background writes (Monday's block when notes finish): Monday keeps the write pending (it survives a restart), retries quietly, and sends it once Obsidian is open. The meeting shows that it is waiting for Obsidian. No window pops up. **(my call)**
- Vault: a **vault name** setting in Monday's Obsidian settings, passed to every CLI call as `vault=<name>` so Monday always writes to the right vault. When it is empty, Monday uses the CLI's default, the active vault, which stands in for "the vault I opened last." The user asked for this setting. If the CLI can list vaults, offering that list in settings is the builder's call.
- Monday owns one marked block at the bottom of the note and never touches anything outside it.
- Every block write, first or regenerate, is one in-Obsidian "look first, then add or swap" step run through the CLI's `eval` inside `app.vault.process`. The user chose this on 2026-12-18 over CLI `append` for the first write: a retried append can glue in a second copy, and large transcripts cannot go through append. The spike showed this in-app path does not lose typing (8/8), so the earlier accepted keystroke risk no longer applies.
- Ticked tasks survive a rewrite, by matching the task text.
- Inside Monday's block, a rewrite keeps only ticks. Any other edit the user makes inside the markers (reworded lines, added tasks, comments) is replaced. The user chose "Monday owns one marked block"; the block should say in one short line that it is Monday's and that notes belong above it. **(my call: the short line)**
- A meeting's note stays in the vault where it was created. Monday remembers that vault and passes it to the CLI (`vault=`) for later updates, even if the vault setting or the active vault has changed since. New notes go to the vault from the setting (or the active vault when it is empty). If the original vault is gone, Monday shows a problem and does not create a duplicate elsewhere. **(my call)**
- One Monday block per recording. When several recordings belong to one calendar event (for example, the user stopped and started again), each recording adds its own block to the event's note, labelled with its start time. A regenerate replaces only that recording's block. Merging recordings into one summary is not part of this. The user chose this.
- Full transcript goes in the same note, folded in a collapsed callout.
- People: speaker names set in Monday plus calendar attendees, each as a plain `[[Name]]`. Obsidian resolves them to person notes anywhere in the vault.
- Daily note: a property on the meeting note links to the day, e.g. `date: "[[2026-12-18]]"`, using the vault's daily note format. The daily note is not edited.
- Three ways a note gets made: the Prep note button, the Send to Obsidian button, and the auto-at-recording setting. Each is optional.
- Prep notes are made only by the per-event button.
- Template: one vault template, used for all three ways a note gets made. Names, folder and template all live in Monday's Obsidian settings.
- Default folder `calendar/meetings` and default name pattern matching **Save…** (`YYYY-MM-DD HHmm Title`). **(my call)**
- The existing export folder setting stays as it is; the user turns it off to avoid duplicate files. **(my call)**
- Prep note contents beyond the template: Monday's properties at the top, and an empty `## Notes` heading if the template does not provide a place to write. **(my call)**
- Which meeting notes are written: Monday's existing notes (summary, decisions, action items), from whichever provider the user already uses. No new prompt. **(my call)**

## Constraints

- Builds on what exists: the export folder and its timing (D20, written on `Ready` and again when notes are written), Markdown rendering rules in `monday_core::transcript`, the local `.ics` calendar and today's schedule (#33), speaker names (People view), and settings that apply without a restart (D17).
- Monday is privacy-first and on-device. The CLI talks to the local Obsidian app; no network.
- D6 still holds: the UI is a thin shell over `monday-core`. Where the Obsidian logic lives is the builder's call within that rule.
- The user's development machine ("thor") is headless and has only Obsidian Sync (`ob`), not the desktop app, so the feature cannot run there. Manual testing happens on the user's desktop; automated checks can use a virtual display as the spike did.
- Desktop only (Windows and Linux are Monday's desktop targets). The CLI exists on both; Windows uses an `Obsidian.com` redirector added to PATH.
- Today the link between a calendar event and a recording is held only in the running app's memory (`calendar.event_meetings` in the Tauri shell state), not stored. Matching a recording to its prep note after a restart needs that link stored, or the hidden id in the note.
- Today's calendar reader keeps only id, title, start and end. It does not read attendees, so attendee links need the `.ics` attendee fields read.
- CLI documentation: https://obsidian.md/help/cli. It documents `create` (with `template=`, `path=`, `overwrite`), `read`, `append`/`prepend` (with `heading=`), `property:set`/`property:read`, `search`, `move`/`rename`, `templates`, `daily:path`. It does not document exit codes, error output, property search, or what `create` does when the file exists without `overwrite`.

## Assumptions to check

Checked by a throwaway spike on 2026-12-18 (Obsidian 1.14.5 and 1.15.1 on Linux under a virtual display; a simulated keyboard stood in for the user). Full results: `scratchpad/obsidian-cli-spike/FINDINGS.md` from that session (not kept in the repo); the facts that matter are copied here.

- [x] **Append while the user types: safe.** CLI `append` left typed text intact in 6/6 runs.
- [x] **Whole-note rewrite built from CLI `read`: unsafe.** `read` returns the file on disk, up to about 2 s behind the editor; `create … overwrite` lost about 28 typed words and moved the cursor in 3/3 runs. **Splicing inside Obsidian (CLI `eval` running `app.vault.process`) was clean in 8/8 runs.** The regenerate splice must go through that path, never read-then-overwrite.
- [x] **Find by hidden id: works.** `search` finds the id in frontmatter and in a body comment, after `rename` and `move`; `[[links]]` are updated.
- [x] **Templates: work.** `create … template=` resolves `{{date}}`, `{{time}}`, `{{title}}`. But `content=` is silently dropped when `template=` is given, so create first, then set properties and append.
- [x] **Errors: not by exit code.** Only "Obsidian not running" exits 1 (stderr). Every other failure exits 0 with an `Error: …`-style line on stdout. "File already exists" is not an error: `create` silently writes `Name 1.md`. Monday must treat any reply other than the expected success output as a failure, and check for an existing file before `create`.
- [x] **`daily:path` ignores dates;** it always returns today. Read the daily note folder and format from the vault's `.obsidian/daily-notes.json` instead.
- [x] **Obsidian closed: the CLI fails in about 10 ms (exit 1) and does not launch it** on Linux. Naming a vault that is not open makes Obsidian open a new window for it. Windows was not tested.
- [x] **Content passing:** literal newlines in one argument pass exactly. `content=` always turns `\n` and `\t` into newline and tab, with no escape, so user text such as `\theta` or `C:\new` is mangled. One argument is capped at 128 KiB on Linux; stdin is ignored. `eval` reading a file Monday wrote handled 200 KB exactly. Transcripts can exceed 128 KiB, so large or backslash-bearing content goes through `eval` reading a temp file.
- [x] **`vault=` must be the first parameter;** anywhere else it is silently ignored and the active vault is used.
- [x] **Startup race:** for about 0.3 s after Obsidian starts, valid commands reply "Command not found" (exit 0). Retry once.
- [x] **Versions:** `heading=` on `append` exists only from 1.15.1. Obsidian auto-updated 1.14.5 → 1.15.1 on first launch.
- [x] **Lists of links** as a property need a JSON array value, e.g. `["[[Ada Lovelace]]","[[Bob]]"]`. `move` does not create missing folders. `read` adds a trailing newline. Each call takes about 6–12 ms.
- [ ] **The user's `.ics` calendar carries attendee names** (not only email addresses): not checked. Check a real export.
- [ ] **Windows behaviour** (the `Obsidian.com` redirector, whether it launches Obsidian, error output): not checked.

## Left to the builder

- Where the code lives (core vs Tauri shell), within D6.
- The exact marker text for Monday's block, the callout type for the transcript, and the property names, as long as they read cleanly in Obsidian.
- How the name pattern is written in settings (tokens or a format string), as long as the default produces the date-first name above.
- How Monday stores the meeting ↔ note link (database column, frontmatter id lookup, or both).
- Button placement and wording, following the Ledger design language.

## First slices

1. **Throwaway CLI spike** (done 2026-12-18, see Assumptions to check): proved append, search, templates and in-app splicing work; read-then-overwrite does not.
2. **Send to Obsidian on a finished meeting:** settings (folder, name pattern, template), create the note from the template, write Monday's block with links, tasks and the folded transcript, and show a clear problem when the CLI is missing. Proves the note format and the CLI path end to end.
3. **Regenerate and find:** the hidden id, finding a renamed or moved note, splicing the block, and keeping ticked tasks. Proves Monday can update a note without harming the user's text.
4. **Prep note and auto-create:** the Prep note button on today's schedule, storing the event ↔ note link, matching the recording to its prep note, attendees as links, and the auto-at-recording toggle without duplicates. Proves the full before / during / after workflow.

## Glossary

- **Monday's block:** the part of a meeting note between Monday's markers, one per recording. Monday writes and rewrites only this part.
- **Prep note:** a meeting note created from a calendar event before the meeting.
- **Hidden id:** a Monday identifier stored in the note so Monday can find it after the user renames or moves it.
- **CLI:** the official Obsidian command-line interface, `obsidian`, which controls the running Obsidian app.
