// Runs INSIDE Obsidian, through `obsidian eval`, loaded from a temp file by
// the loader in cli.rs. The only code that changes a note's text.
//
// Why in-app: `vault.process` and `fileManager.processFrontMatter` compute
// the new text from the editor's current content atomically. A CLI
// `read` → overwrite loses typing (spike: ~28 words, 3/3 runs).
//
// Contract with block.rs (`Payload`, tagged by `op`):
//   { op: "create", key, path, template: string|null, properties }
//   { op: "upsert", key, path_hint, properties, block: { begin, end, text } }
//   properties = { day, people, calendar_event }
// Marker strings come from block.rs (the single place they are built); this
// file only searches for them, so the two can never disagree.
// Returns { ok: true, path, vault } or { ok: false, error: "note-gone" |
// "path-taken" | "markers-damaged" | "owned-by-other" , detail }.
//
// Only public plugin API is used: app.vault, app.metadataCache,
// app.fileManager, app.vault.adapter, window.moment.
//
// Pure helpers (firstText, findBlock, upsert, carryTicks, mergePeople) are exported for
// `note.test.mjs` (node --test), which covers: append to empty / no trailing
// newline / existing blocks; replace in place; ticks carried by text; ticks
// dropped for removed tasks; user text above and between blocks byte-equal;
// one marker missing → markers-damaged; text containing "$&" (no
// String.replace patterns are used, only slice/concat).

"use strict";

const KEY_PROP = "monday-note";

async function apply(app, p) {
  return p.op === "create" ? create(app, p) : update(app, p);
}

// Exclusive create (graft from candidate B). Idempotent:
// - a file anywhere already carries p.key → Monday created it before a
//   crash: return it unchanged;
// - a file at p.path without the key → "path-taken" (never overwrite);
// - else ONE app.vault.create(p.path, firstText(...)), creating missing
//   folders first (CLI `move` does not, and neither may create).
async function create(app, p) {
  // TODO:
  // const existing = byKey(app, p.key); if (existing) return ok(existing)
  // if (app.vault.getAbstractFileByPath(p.path)) return { ok: false, error: "path-taken" }
  // await ensureFolder(app, parentOf(p.path))
  // const day = await dayLink(app, p.properties.day)
  // const file = await app.vault.create(p.path, firstText(p.template ?? "", p.key, day, p.properties))
  // return ok(file)
}

// The new note's whole text: the template with Monday's properties merged
// into its frontmatter (parseYaml/stringifyYaml from the obsidian module, or
// a minimal merge when the template has none), then "## Notes\n\n" if the
// template body has no heading line. Pure; tested.
function firstText(template, key, day, properties) {
  // TODO
}

async function update(app, p) {
  const file = locate(app, p);
  if (!file) return { ok: false, error: "note-gone" };

  const day = await dayLink(app, p.properties.day);
  // Frontmatter first: atomic, merges with what the user has.
  await app.fileManager.processFrontMatter(file, (fm) => {
    // TODO:
    // if (fm[KEY_PROP] && fm[KEY_PROP] !== p.key) throw owned-by-other
    // fm[KEY_PROP] = p.key
    // if (fm.date == null) fm.date = day                 // "[[2026-12-18]]"
    // fm.people = mergePeople(fm.people, p.properties.people)   // list of "[[Name]]"
    // if (p.properties.calendar_event && fm["calendar-event"] == null) fm["calendar-event"] = ...
  });

  {
    let error = null;
    await app.vault.process(file, (text) => {
      // A throw inside process would leave the note as it was; we return
      // the text unchanged and report instead, so nothing half-applies.
      const r = upsert(text, p);
      if (r.error) { error = r.error; return text; }
      return r.text;
    });
    if (error) return { ok: false, error };
  }
  return { ok: true, path: file.path, vault: app.vault.getName() };
}

// The note for this payload, or null.
// 1. The hint path, if its cached frontmatter key is p.key.
// 2. Otherwise byKey: any markdown file whose cached frontmatter key is
//    p.key (survives rename and move; exact match, unlike CLI substring
//    search). Every Monday note has its key from its first byte, so there is
//    no keyless state to claim.
function locate(app, p) {
  // TODO: as above. Scan: app.vault.getMarkdownFiles().find(f =>
  //   app.metadataCache.getFileCache(f)?.frontmatter?.[KEY_PROP] === p.key)
}

// "[[<daily-notes folder>/<moment(day).format(format)>]]", from
// `${app.vault.configDir}/daily-notes.json` ({folder, format}; defaults:
// root, "YYYY-MM-DD"). `daily:path` ignores dates (spike), so not used.
async function dayLink(app, day) {
  // TODO: adapter.exists/read; JSON.parse in try; window.moment(day, "YYYY-MM-DD").format(fmt)
}

// The block's [begin, end) range in text, null if absent, or "damaged"
// if exactly one of its markers is present (user edited a marker: refuse
// rather than guess where Monday's block ends).
function findBlock(text, begin, end) {
  // TODO: indexOf both; end must come after begin; return {from, to} | null | "damaged"
}

// New text for the note, or { error }.
// - block present: replace exactly its range with carryTicks(old, new).
// - block absent: append at the end, separated by one blank line. Blocks of
//   several recordings therefore sit in the order they were first written.
// - more than one begin marker for this id → "markers-damaged".
// Everything outside the replaced range is kept byte for byte.
function upsert(text, p) {
  // TODO
}

// Copy ticks from the old block into the new one: a task line in `next`
// ("- [ ] text") becomes "- [x] text" when `prev` has a ticked task
// ("- [<any non-space>] text") with the same text after trimming and
// collapsing whitespace. Counted as a multiset (graft from candidate C): two
// ticked "Send notes" in prev tick at most two in next. Everything else in
// `prev` is discarded (the block is Monday's; brief decision).
function carryTicks(prev, next) {
  // TODO: Map<key, count> of ticked keys from prev; walk next, decrement on use.
}

// Existing list (or string, or undefined) ∪ names, as "[[Name]]", deduped
// case-insensitively, user's entries first and untouched.
function mergePeople(existing, names) {
  // TODO
}

module.exports = apply;
module.exports.firstText = firstText;
module.exports.findBlock = findBlock;
module.exports.upsert = upsert;
module.exports.carryTicks = carryTicks;
module.exports.mergePeople = mergePeople;
