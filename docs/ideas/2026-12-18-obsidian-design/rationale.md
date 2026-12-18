# Obsidian meeting notes: design

Brief: [../2026-12-18-obsidian-meeting-notes.md](../2026-12-18-obsidian-meeting-notes.md). Module map: [module-map.md](module-map.md). Sketch: [sketch/](sketch/) (types, signatures, `todo!()` bodies, pseudocode; not compiled).

## Problem

Each meeting should be one note in the user's Obsidian vault. The user writes in it, and Monday adds one block per recording. Monday must never change text outside its blocks, even while the user is typing. It must keep working across restarts and while Obsidian is closed.

Why the shape is not obvious (from the code walkthrough and the CLI spike of 2026-12-18):

- Rewriting a note from CLI `read` loses typing. Only edits made inside Obsidian (`app.vault.process`, reached through CLI `eval`) are safe.
- The CLI reports most failures on stdout with exit 0. It rewrites `\n` and `\t` in every argument and caps one argument at 128 KiB. `create` silently writes `Name 1.md` instead of failing. `vault=` only works as the first argument, and naming a vault that is not open opens a window. The CLI does not launch Obsidian.
- Today the calendar-event-to-meeting link lives only in the Tauri shell's memory, one meeting per event. The export folder writes files while holding the UI mutex. The Markdown export escapes `[[` and `- [ ]`.

Constraints kept: D6 (core has no UI), D12 (dedicated threads), D17 (settings apply live), D21 (the page passes ids; Rust resolves paths), append-only migrations, and the export folder unchanged.

## Usage (caller's view)

```rust
// Settings (D17). Android sends None.
engine.send(Command::UseObsidian(Some(ObsidianSetup {
    program: "obsidian".into(),
    vault: VaultName::new(""),                       // None: the active vault
    folder: VaultFolder::parse("calendar/meetings")?,
    name: NamePattern::parse("{date} {time} {title}")?,
    template: Some("Meeting".into()),
    create_on_record: true,
})));

// The two buttons. Ids only. Each ends in exactly one Event::Obsidian(NoteOpened | Failed).
engine.send(Command::PrepNote(event_id));
engine.send(Command::SendToObsidian(meeting));

// What the meeting page shows.
match engine.store().note_link(meeting)? {
    None => {}                                        // no note
    Some(NoteLink::Sent { path, .. }) => {}           // "In Obsidian: path"
    Some(NoteLink::Waiting { reason, .. }) => {}      // "Waiting for Obsidian: reason"
}
```

**Call site 1: the shell when notes are ready.** Nothing new. The engine already knows when a meeting is `Ready`, when notes are written and when a redo finishes, and tells its own Obsidian thread. `Shell::on_engine_event` keeps its `export_ready` call. The only new shell code is in `AppState::apply`:

```rust
Event::Obsidian(ObsidianEvent::Failed { subject, error }) => self.problem(obsidian_problem(&subject, &error)),
Event::Obsidian(ObsidianEvent::LinkChanged { meeting }) => Reaction { reload: self.shown() == Some(*meeting), ..Default::default() },
```

**Call site 2: the Prep note command.**

```rust
#[tauri::command(async)]
pub fn prep_obsidian_note(shell: State<'_, Shell>, event_id: String) {
    shell.send(Command::PrepNote(event_id)); // opens Obsidian if needed; creates the note or opens the existing one
}
```

**Call site 3: retries.** Inside the worker only. Nothing outside can trigger or see a retry, except through `NoteLink::Waiting`.

```rust
worker.catch_up();  // on start: finish interrupted creates, compare every linked block
loop {
    let wait = if worker.setup.is_some() && store.waiting_meetings()?.len() > 0 { RETRY_EVERY } else { FOREVER };
    match queue.recv_timeout(wait) {
        Ok(request) => worker.handle(request),
        Err(Timeout) => worker.retry_waiting(),  // quiet; stops at the first "Obsidian closed"
        Err(Disconnected) => break,
    }
}
```

## Shape

**Where it lives.** All Obsidian behaviour is one more engine thread in `monday-core`, `monday-obsidian`, next to the notes and calendar threads. The facts that trigger writes are engine facts (`Ready`, notes written, redo done, recording started, calendar match), and the engine already passes exactly these between its threads. Running an external tool from core has precedent: the Claude and Codex notes providers. D6 forbids UI dependencies in core, not processes. The shell forwards settings and two commands and shows what the core reports.

**Data first** (`store/vault.rs`, one migration):

- `meetings.calendar_event`: the occurrence a meeting was recorded for. Many meetings can share one. Set at creation by `Command::StartRecordingForEvent`, or later by `link_to_calendar`. It replaces the shell's in-memory `pending_event`, `recording_event` and `event_meetings` (subtract before you add: three volatile fields go, one column comes in).
- `vault_notes(key UNIQUE, vault, path, calendar_event UNIQUE, created)`: `key` is the hidden id in the note's `monday-note` property. `path` is a hint. `vault` is fixed when the note is made. `UNIQUE(calendar_event)` is the anti-duplicate rule, enforced before any file exists.
- `vault_blocks(meeting_id PK, note_id, sent_hash, waiting)`: one block per recording. The block id in the markers is derived (`<note key>/<meeting id>`) and never stored.

**One lookup.** `note_for(meeting)` = the note the meeting's block is bound to, otherwise the note for the meeting's `calendar_event`. "A recording uses its event's prep note" and "several recordings share one note" both fall out of it.

**Desired vs applied, by comparison.** A block needs writing when the hash of the block rendered from the store now differs from `sent_hash`, the hash of what `note.js` last confirmed. Triggers are hints to compare. On start, the worker compares every linked block. So a lost hint, a crash at any point, or a duplicate hint costs at most one idempotent write, and only a hash is stored. This is make-operations-idempotent, and single source of truth: the store is the desired state, and nothing else keeps a copy.

**Two in-app operations, one script.** `note.js` runs inside Obsidian through `eval`:

- `create`: one exclusive `app.vault.create` whose text is the resolved template (`template:read … resolve`) with Monday's frontmatter, key included, merged in. If a file anywhere already carries the key, that is success (it was created before a crash). If a keyless file sits at the path, that is `path-taken`, and the worker picks the next free name.
- `upsert`: find the note (hint path, else an exact scan of cached frontmatter for the key; survives renames and moves), merge frontmatter with `processFrontMatter`, then inside `app.vault.process` replace this recording's block or append it, carrying ticks across.

Creation order: insert the `vault_notes` row (`created = 0`), then `create`, then mark `created = 1`. A crash anywhere is healed by running `create` again. There is no keyless state, so there is no adoption logic.

**Content never travels in argv.** The payload and the script go in temp files. The only argument is a short `Loader` whose type refuses backslashes and anything over 4 KiB. The CLI's escape rewriting and size caps (128 KiB on Linux, about 32 KiB for a whole Windows command line) cannot touch content. That is encode-lessons-in-structure: the quirks are impossible to hit, not branched around.

**Markers in one place.** Only `block.rs` builds marker strings; `note.js` receives them and only searches. Meeting text is folded to one line and `<!--`/`-->` inside it are defused, so meeting text cannot fake a marker. A missing or duplicated marker is `markers-damaged`: Monday writes nothing and raises a problem.

**Ticks.** Copied from the old block to the new one by task text, trimmed and whitespace-collapsed, counted as a multiset. Everything else inside the block is Monday's.

**Calendar matching.** Linking a recording to an event uses new occurrence-level rules, not `best_match` (which tells titles apart and stays for auto-titling). At recording start: the one event whose time contains the start instant (up to 5 minutes early). After processing: the one event overlapping at least half the meeting. Two candidates means no link, so a recording never joins the wrong prep note.

**Loud and quiet are one private enum.** Loud (buttons, auto-create): launch Obsidian with `obsidian://open` if needed, wait for `version`, raise problems, open the note. Quiet (background): never launch, and write only when the note's vault is the active vault, checked without `vault=`, so no window ever opens. Otherwise record the reason in `waiting`.

**One actor, one writer.** The worker is the only writer of the Obsidian tables (store write methods are `pub(crate)`). A Prep click racing auto-create for the same event is serialised: the second finds the first note. Slow work never touches the UI mutex.

**Interface depth.** Public surface: three commands, one event enum, one store read (`note_link`, plus `meetings_for_events` / `notes_for_events` for the schedule), and the setting types. Hidden: CLI wire rules and output parsing, vault resolution and launching, free-name picking, template resolution, crash-safe creation, the daily-note link (computed in-app with Obsidian's own `moment` and `daily-notes.json`), people merging, block rendering, tick carry-over, retries.

**Deliberately not done.** No raw file writes into the vault. No CLI `append`, `search`, `property:set` or `create`. Nothing synced back except ticks. No change to the export folder. No reconnection of moved calendar events.

## Synthesis decision

Three candidates (A: Claude Opus 5.5, B: GPT-6.1 Sol, C: Gemini 4 Neon) designed independently. A cross-judge (GPT-6.1 Sol, high) scored them and recommended **B** as the base for its crash recovery. I picked **A** as the base and grafted B's two crash-recovery ideas into it, which closes the gaps the judge found in A without B's heavier machinery.

- **Why A as base:** the deepest interface (three commands, one event, one read); it deletes the shell's volatile calendar state instead of hydrating a copy; one write script instead of append plus fallback plus eval; daily-note links via Obsidian's own `moment`; quiet writes that provably never open a window.
- **From B:**
  - Exclusive creation whose first text already carries the hidden id, with the database row inserted first. This removes A's crash window between "file created" and "row inserted" and A's "adopt a keyless file" question.
  - Recovering missed changes by comparison on start. Simplified from B's fingerprints plus job table to one `sent_hash` per block, compared against a fresh render. A's `owed` flag is gone.
- **From C:** multiset tick matching; stopping a retry pass at the first "Obsidian closed".
- **From the judge:** occurrence-level matching (`sole_event_at` / `sole_event_over`), since `best_match` rejects a zero-length span and only distinguishes titles; store vault names, not ids (only `vault=<name>` is documented).
- **Rejected:**
  - B's `obsidian_jobs` table, creation plans and per-recording UUIDs: the row-first create plus hash comparison gives the same recovery with less state.
  - B's and C's CLI `append` for the first write: a retried append after a lost reply duplicates the block, and large or backslash content needs the eval path anyway.
  - C's hydrated in-memory event map (split ownership).
  - C's Rust re-implementation of Moment formats and its daily link without the folder.
  - C's background calls with `vault=`, which open a window when that vault is closed.
  - B's and C's placement in the shell: their argument rested on D6, which forbids UI dependencies, not processes.

## Tradeoffs accepted

- We accept a JavaScript file in the core, tested with `node --test`, in exchange for splicing and tick carry-over that run atomically against the editor's live text.
- We accept that the first write is the in-app upsert, not CLI `append`, in exchange for one idempotent write path. The block still lands at the bottom. The user confirmed this on 2026-12-18, and the brief is updated.
- We accept creating notes with `template:read … resolve` plus an in-app create, instead of `create template=`, in exchange for a note that has its id from the first byte.
- We accept rendering and hashing every linked block on start, in exchange for never losing an update. Linked blocks are few, and rendering is local.
- We accept relying on Obsidian's public plugin API through `eval` (`vault.create`, `vault.process`, `processFrontMatter`, `metadataCache`).
- We accept that background writes wait until the note's vault is the active one, in exchange for never opening a window. A user with two vault windows may wait longer.
- We accept moving the calendar link into the core and changing `CalendarListing.event_meetings` to a list per event.
- We accept that a calendar occurrence moved after prepping loses its link to the prep note (its id changes). The user can Send to Obsidian. No title guessing.

## Alternatives considered

- **A shell-side worker fed from `on_engine_event` (B and C).** Exposes engine timing to the shell, which must map events to writes, and adds a second actor with its own lifecycle. Hides the same CLI details. Lost on depth and on D6's "thin shell".
- **A persistent job queue with rendered payloads.** Payloads go stale when notes change again, and it duplicates the store. Lost to the hash comparison, which is smaller and always current.
- **Native CLI commands for each step (`create template=`, `property:set`, `append`).** Several non-idempotent steps with crash gaps between them, plus the eval path anyway for large content. Lost on robustness and on having two ways to write.

## Open questions and risks

- **Riskiest: can Obsidian read Monday's temp files?** A sandboxed Obsidian (Flatpak or Snap) may not see Monday's data folder. If not, should the payload be staged inside the vault's config folder instead, or inlined (base64) for small blocks?
- **`eval` with `await` and `app.vault.create`** are proven on 1.15.1 only (creation via eval not yet tested). Should Monday require Obsidian 1.15.1 or newer?
- **Windows** is untested: the `Obsidian.com` redirector, its error output, `cmd /c start` for `obsidian://`, and forward-slash paths in Node.
- **Attendee names** in the user's real `.ics` are unchecked. Without a `CN`, the attendee list is simply empty.

## Next implementation step

Write `note.js` with `note.test.mjs` (create, upsert, ticks, damaged markers) and `cli.rs`'s `classify` with tests against the spike's recorded replies, then prove `create` through `eval` against a disposable vault, including a crash right after creation.
