# Module map

Base: candidate A, with grafts from B and C (see rationale.md, "Synthesis decision"). Sketch files are in `sketch/`, at the paths they would have in the repo.

All Obsidian behaviour lives in `monday-core`, as one more engine thread. The Tauri shell forwards settings and two button presses, and shows what the core reports. The page passes ids.

## New files

### `crates/core/src/obsidian/mod.rs`: the public surface

- Owns: `ObsidianSetup`, the validated setting types (`VaultName`, `VaultFolder`, `NamePattern`), `NoteLink` (what the page shows), `ObsidianEvent`, `Subject`, `ObsidianError`.
- States the module's invariants: every note-text write goes through `note.js`; content never travels in argv; `vault=` first; success decided by parsing output; background writes never open a window.
- Public, but small: 3 commands, 1 event enum, 1 store read.

### `crates/core/src/obsidian/cli.rs`: private

- The only code that builds argv for `obsidian` and reads what it prints.
- Puts `vault=` first, sorts each reply into an outcome (exit code + stdout), retries the startup race once.
- `Loader` is a type that cannot hold a backslash. It is the only text that travels in argv.

### `crates/core/src/obsidian/block.rs`: private, pure

- Store data → `Payload` (`Create` with the first text's properties, or `Upsert` with one block).
- Owns the marker strings, the block layout, the text-folding rule, `BlockId` (`<note key>/<meeting id>`), the block hash, the people list and the local day.

### `crates/core/src/obsidian/note.js`: private, runs inside Obsidian

- The only code that changes a note's text.
- Two operations:
  - `create`: exclusive `app.vault.create` of the template text with Monday's frontmatter (key included) merged in. Idempotent: a file already carrying the key is success; a keyless file at the path is `path-taken`.
  - `upsert`: find the note (hint path, else a scan of cached frontmatter for `monday-note`), merge frontmatter, then replace or append this recording's block inside `app.vault.process`, carrying ticks across as a multiset.
- Embedded with `include_str!`. Written to a temp file and loaded by `Loader`.

### `crates/core/src/obsidian/note.test.mjs`

- `node --test` checks for `firstText`, `upsert`, `carryTicks`, `findBlock` and `mergePeople`.
- Gets a `just` recipe next to the existing verify scripts.

### `crates/core/src/obsidian/worker.rs`: private

- The `monday-obsidian` thread: Prep, Send, Started, Changed, Templates, and the retry timer.
- The only writer of the Obsidian tables.
- Owns loud vs quiet mode, launching Obsidian, the crash-safe create (row first, then exclusive create), the start-up catch-up, and the hash comparison that decides whether a block needs writing.

### `crates/core/src/store/vault.rs`

- The migration: `meetings.calendar_event`, `vault_notes` (with `created`), `vault_blocks` (with `sent_hash` and `waiting`; no owed flag).
- Write methods are `pub(crate)`, for the worker only.
- Read methods are `pub`, for the shell: `note_link`, `meetings_for_events`, `notes_for_events`.

### `crates/core/src/process.rs`

- The child-process runner moved out of `notes/cli.rs` (no shell, `CREATE_NO_WINDOW`, deadline, friendly `NotFound`).
- Then shared by the notes CLIs and the Obsidian CLI. Same code, new home.

## Changed files

### Core

- `crates/core/src/lib.rs`: `pub mod obsidian;` and `mod process;`.
- `crates/core/src/engine.rs`:
  - New commands `StartRecordingForEvent`, `UseObsidian`, `PrepNote`, `SendToObsidian`.
  - `Event::Obsidian`, `Config::with_obsidian`, `Engine::obsidian_templates`.
  - Spawns the thread. Sends `Started` / `Changed` from the engine thread, the processor and the notes thread.
  - `CalendarRequest::Match` unchanged (titles). New `CalendarRequest::Sole` (one occurrence, for linking) and `CalendarRequest::Get` (one occurrence by id).
  - `link_to_calendar` is shared by the worker and `auto_title_from_calendar`.
- `crates/core/src/calendar.rs`: `CalendarEvent.attendees` (the CN of each ATTENDEE and the ORGANIZER), plus `sole_event_at` / `sole_event_over` (occurrence-level matching; `best_match` stays for titles).
- `crates/core/src/meeting.rs`: `Meeting.calendar_event`.
- `crates/core/src/store/mod.rs`:
  - `create_meeting(started_at, calendar_event)`.
  - The `meeting()` read fills `calendar_event`.
  - `mod vault;`.
- `crates/core/src/store/schema.rs`: appends `vault::MIGRATION`.
- `crates/core/src/notes/cli.rs`: uses `crate::process::run`.
- `docs/ARCHITECTURE.md`:
  - New decision: "Obsidian notes: in-app create and upsert through the CLI's eval; desired vs applied by block hash."
  - Lifecycle note: which events trigger the Obsidian thread.

### Shell (`crates/monday/src-tauri/src`)

- `settings.rs`: `ObsidianSettings`, plus `SettingsChange::Obsidian` → `Command::UseObsidian`.
- `state.rs`:
  - Deletes `CalendarState.{pending_event, recording_event, event_meetings}`.
  - `apply` handles `Event::Obsidian`: `Failed` becomes a problem, `LinkChanged` reloads the detail.
- `shell.rs`: `start_recording_for_event` and `start_capture` carry the event into `Command::StartRecordingForEvent`.
- `commands.rs` and `lib.rs`: `prep_obsidian_note`, `send_to_obsidian`, `obsidian_templates`.
- `views.rs`:
  - `MeetingDetail.obsidian: Option<NoteLink>`.
  - `CalendarListing.event_meetings` becomes `Vec<u64>` per event, and gains `event_notes`.
  - The recording's `calendar_event_id` now comes from `Meeting`.
- `library.rs`: unchanged. `export_ready` is unchanged.

### Page (`crates/monday/src`)

- `bindings.ts`: regenerated.
- `api.ts`: 3 calls.
- `Calendar.tsx`: a Prep note / Open note button per event.
- `calendarModel.ts`: reads the list of meetings per event.
- `MeetingPane.tsx`: a Send to Obsidian button and a quiet status line.
- `SettingsDialog.tsx`: the Obsidian section (desktop only), with a template picker from `obsidianTemplates()`.

## Data flow, three files deep

- **The user clicks a button:**
  1. The page sends a command.
  2. The core runs the worker.
  3. `cli` and `note.js` do the work.
- **Notes finish:**
  1. The notes thread sends `Changed`.
  2. The worker runs.
  3. `block` and `note.js` do the work.
- **The page shows status:** `store.note_link`, then a view.
