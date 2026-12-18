// Runs INSIDE Obsidian, through `obsidian eval`. The Rust side writes this
// file and a JSON payload to temp files, and the `eval` code is a short
// loader that reads both (see `cli.rs`). This is the only code that changes
// the text of a note.
//
// Why in-app: `vault.create`, `vault.process` and
// `fileManager.processFrontMatter` act on the editor's current text
// atomically. A CLI `read` followed by an overwrite loses what the user is
// typing (spike, 2026-12-18).
//
// Payload, built by `block.rs`:
//   { op: "create", key, path, template: string|null, properties }
//   { op: "upsert", key, path_hint, properties, block: { begin, end, text } }
//   { op: "locate", key, path_hint }   (changes nothing)
//   properties = { day: "YYYY-MM-DD", people: [names], calendar_event: string|null }
// The marker strings are built only in `block.rs`. This file only searches
// for them.
//
// Result: { ok: true, path, vault } or { ok: false, error, detail }, where
// error is "note-gone" | "path-taken" | "markers-damaged" | "owned-by-other".
//
// Only Obsidian's public plugin API is used: app.vault, app.metadataCache,
// app.fileManager, app.vault.adapter, and the global `moment`.
//
// The pure helpers are exported for `note.test.mjs` (`node --test`).

"use strict";

const KEY_PROP = "monday-note";
const DATE_PROP = "date";
const PEOPLE_PROP = "people";
const EVENT_PROP = "calendar-event";

async function apply(app, p) {
  if (p.op === "create") return create(app, p);
  if (p.op === "upsert") return update(app, p);
  if (p.op === "locate") return locate(app, p);
  return { ok: false, error: "unknown-op", detail: String(p.op) };
}

// Where the note carrying p.key is now, for opening it after a rename.
async function locate(app, p) {
  const file = (await keyedAt(app, p.path_hint, p.key)) || byKey(app, p.key);
  return file ? ok(app, file) : { ok: false, error: "note-gone", detail: p.key };
}

// Exclusive create. Running it twice is safe:
// - a note already carrying p.key → it was made before (say, before a
//   crash): return it unchanged;
// - a file at p.path without the key → "path-taken" (never overwrite);
// - folders and the file name match what the vault has whatever their case,
//   and the note takes the vault's spelling (see `findPath`);
// - otherwise one `vault.create` whose text has the key from the first byte.
async function create(app, p) {
  const existing = (await keyedAt(app, p.path, p.key)) || byKey(app, p.key);
  if (existing) return ok(app, existing);
  const folder = await ensureFolder(app, parentOf(p.path));
  const name = p.path.slice(p.path.lastIndexOf("/") + 1);
  const path = folder ? `${folder}/${name}` : name;
  if (findPath(app, path)) return { ok: false, error: "path-taken", detail: path };
  const day = await dayLink(app, p.properties.day);
  const file = await app.vault.create(
    path,
    firstText(p.template || "", p.key, day, p.properties),
  );
  return ok(app, file);
}

async function update(app, p) {
  const file = (await keyedAt(app, p.path_hint, p.key)) || byKey(app, p.key);
  if (!file) return { ok: false, error: "note-gone", detail: p.key };

  // Check the block before touching anything, so a refused write changes
  // nothing at all (not even the frontmatter).
  const current = await app.vault.read(file);
  const check = upsert(current, p.block);
  if (check.error) return { ok: false, error: check.error, detail: file.path };

  const day = await dayLink(app, p.properties.day);
  let owner = null;
  await app.fileManager.processFrontMatter(file, (fm) => {
    if (fm[KEY_PROP] !== undefined && fm[KEY_PROP] !== p.key) {
      owner = String(fm[KEY_PROP]);
      return;
    }
    mergeProperties(fm, p.key, day, p.properties);
  });
  if (owner !== null) return { ok: false, error: "owned-by-other", detail: owner };

  let error = null;
  await app.vault.process(file, (text) => {
    const result = upsert(text, p.block);
    if (result.error) {
      // The user damaged a marker between our check and now: keep their text.
      error = result.error;
      return text;
    }
    return result.text;
  });
  if (error) return { ok: false, error, detail: file.path };
  return ok(app, file);
}

function ok(app, file) {
  return { ok: true, path: file.path, vault: app.vault.getName() };
}

// The file at `path` if it carries `key`. Reads the text when the metadata
// cache has no entry yet (a note created a moment ago).
async function keyedAt(app, path, key) {
  if (!path) return null;
  const file = app.vault.getAbstractFileByPath(path);
  if (!file || !isMarkdown(file)) return null;
  const cached = app.metadataCache.getFileCache(file);
  if (cached && cached.frontmatter) {
    return cached.frontmatter[KEY_PROP] === key ? file : null;
  }
  return keyOf(await app.vault.read(file)) === key ? file : null;
}

// Any note whose frontmatter carries `key`. Finds a note after the user
// renamed or moved it. Exact match, unlike CLI search (substring).
function byKey(app, key) {
  return (
    app.vault
      .getMarkdownFiles()
      .find((f) => app.metadataCache.getFileCache(f)?.frontmatter?.[KEY_PROP] === key) || null
  );
}

function isMarkdown(file) {
  return typeof file.extension === "string" && file.extension === "md";
}

// The file or folder at `path`, whatever its case. Obsidian's lookups are
// exact, but Windows and macOS file names ignore case: making "calendar"
// beside the vault's "Calendar" fails there with "Folder already exists".
function findPath(app, path) {
  const exact = app.vault.getAbstractFileByPath(path);
  if (exact) return exact;
  const lower = path.toLowerCase();
  return app.vault.getAllLoadedFiles().find((f) => f.path.toLowerCase() === lower) || null;
}

// Makes `folder` and its parents where missing. Returns its path as the
// vault spells it.
async function ensureFolder(app, folder) {
  let path = "";
  for (const part of folder ? folder.split("/") : []) {
    const want = path ? `${path}/${part}` : part;
    const found = findPath(app, want);
    path = found ? found.path : want;
    if (!found) await app.vault.createFolder(path);
  }
  return path;
}

function parentOf(path) {
  const slash = path.lastIndexOf("/");
  return slash < 0 ? "" : path.slice(0, slash);
}

// "[[<folder>/<name>]]" for the daily note of `day`, using the vault's
// daily-notes settings and Obsidian's own moment. The CLI's `daily:path`
// ignores dates (spike), so it is not used.
async function dayLink(app, day) {
  let config = {};
  const file = `${app.vault.configDir}/daily-notes.json`;
  try {
    if (await app.vault.adapter.exists(file)) config = JSON.parse(await app.vault.adapter.read(file));
  } catch (_) {
    config = {};
  }
  const moment = globalThis.moment;
  return dailyLink(config, day, (format) => moment(day, "YYYY-MM-DD").format(format));
}

// Pure: the link for `day` given the daily-notes config and a formatter.
// Defaults are the core plugin's: format YYYY-MM-DD, folder at the root.
function dailyLink(config, day, format) {
  const fmt = typeof config.format === "string" && config.format.trim() ? config.format.trim() : "YYYY-MM-DD";
  const folder = typeof config.folder === "string" ? config.folder.trim().replace(/^\/+|\/+$/g, "") : "";
  const name = format(fmt);
  return `[[${folder ? `${folder}/${name}` : name}]]`;
}

// Pure: Monday's properties merged into frontmatter `fm` (an object, as
// processFrontMatter gives it). Never removes or rewrites a value the user
// set, except adding people to the people list.
function mergeProperties(fm, key, day, properties) {
  fm[KEY_PROP] = key;
  if (fm[DATE_PROP] === undefined || fm[DATE_PROP] === null || fm[DATE_PROP] === "") fm[DATE_PROP] = day;
  if (properties.people.length > 0) fm[PEOPLE_PROP] = mergePeople(fm[PEOPLE_PROP], properties.people);
  if (properties.calendar_event && (fm[EVENT_PROP] === undefined || fm[EVENT_PROP] === null)) {
    fm[EVENT_PROP] = properties.calendar_event;
  }
}

// Pure: the existing people list (a list, a single string, or missing) with
// `names` added as "[[Name]]". The user's entries stay first and unchanged.
// Duplicates are found without case, ignoring [[ ]] and any "|alias".
function mergePeople(existing, names) {
  const list = Array.isArray(existing)
    ? existing.slice()
    : existing === undefined || existing === null || existing === ""
      ? []
      : [existing];
  const seen = new Set(list.map(personKey));
  for (const name of names) {
    const k = personKey(name);
    if (!k || seen.has(k)) continue;
    seen.add(k);
    list.push(`[[${name.trim()}]]`);
  }
  return list;
}

function personKey(entry) {
  return String(entry)
    .trim()
    .replace(/^\[\[/, "")
    .replace(/\]\]$/, "")
    .split("|")[0]
    .trim()
    .toLowerCase();
}

// Pure: the first text of a new note. The template (already resolved by
// `template:read … resolve`) with Monday's properties added to its
// frontmatter, and a "## Notes" heading when the template body has none, so
// the user has a place to write above Monday's blocks.
function firstText(template, key, day, properties) {
  const { frontmatter, body } = splitFrontmatter(template);
  const lines = frontmatter === null ? [] : frontmatter.split("\n");
  const has = (prop) => lines.some((l) => l.startsWith(`${prop}:`));
  const add = [];
  if (!has(KEY_PROP)) add.push(`${KEY_PROP}: ${yamlString(key)}`);
  if (!has(DATE_PROP)) add.push(`${DATE_PROP}: ${yamlString(day)}`);
  if (!has(PEOPLE_PROP) && properties.people.length > 0) {
    add.push(`${PEOPLE_PROP}:`);
    for (const name of mergePeople([], properties.people)) add.push(`  - ${yamlString(name)}`);
  }
  if (!has(EVENT_PROP) && properties.calendar_event) {
    add.push(`${EVENT_PROP}: ${yamlString(properties.calendar_event)}`);
  }
  const yaml = [...lines.filter((l, i) => !(i === lines.length - 1 && l === "")), ...add].join("\n");
  let rest = body;
  if (!/^#{1,6} /m.test(rest)) rest = rest.replace(/\s*$/, "") + (rest.trim() ? "\n\n" : "") + "## Notes\n\n";
  return `---\n${yaml}\n---\n${rest}`;
}

// Pure: { frontmatter: string|null, body }. Frontmatter is the text between
// a first line "---" and the next line "---", without the fences.
function splitFrontmatter(text) {
  const normal = text.replace(/\r\n/g, "\n");
  if (!normal.startsWith("---\n")) return { frontmatter: null, body: normal };
  const close = normal.indexOf("\n---", 3);
  if (close < 0) return { frontmatter: null, body: normal };
  const after = normal.indexOf("\n", close + 4);
  const fence = normal.slice(close + 1, after < 0 ? undefined : after);
  if (fence.trim() !== "---") return { frontmatter: null, body: normal };
  return {
    frontmatter: normal.slice(4, close + 1),
    body: after < 0 ? "" : normal.slice(after + 1),
  };
}

// A YAML double-quoted scalar. JSON strings are valid YAML here.
function yamlString(s) {
  return JSON.stringify(String(s));
}

// Pure: where the block sits in `text`. null when absent, "damaged" when its
// markers are not exactly one begin followed by one end.
function findBlock(text, begin, end) {
  const from = text.indexOf(begin);
  const endAt = text.indexOf(end);
  if (from < 0 && endAt < 0) return null;
  if (from < 0 || endAt < 0 || endAt < from) return "damaged";
  if (text.indexOf(begin, from + begin.length) >= 0) return "damaged";
  if (text.indexOf(end, endAt + end.length) >= 0) return "damaged";
  return { from, to: endAt + end.length };
}

// Pure: the note's new text, or { error }. A block that is there is replaced
// in place, carrying ticks across. A block that is not there goes at the
// end, after one blank line, so the blocks of several recordings sit in the
// order they were first written. Everything outside the block is kept byte
// for byte. String.replace is never used, so "$&" in text stays literal.
function upsert(text, block) {
  const at = findBlock(text, block.begin, block.end);
  if (at === "damaged") return { error: "markers-damaged" };
  if (at) {
    const next = carryTicks(text.slice(at.from, at.to), block.text);
    return { text: text.slice(0, at.from) + next + text.slice(at.to) };
  }
  const sep = text === "" || text.endsWith("\n\n") ? "" : text.endsWith("\n") ? "\n" : "\n\n";
  return { text: text + sep + block.text + "\n" };
}

const TASK = /^(\s*[-*+] \[)(.)(\] )(.*)$/;

// Pure: `next` with each open task ticked when `prev` had the same task
// ticked. Tasks match on their text, trimmed and with whitespace collapsed.
// Counted: two ticked "Send notes" tick at most two in `next`. Everything
// else in `prev` is dropped: the block is Monday's.
function carryTicks(prev, next) {
  const ticked = new Map();
  for (const line of prev.split("\n")) {
    const m = TASK.exec(line);
    if (m && m[2] !== " ") {
      const k = taskKey(m[4]);
      ticked.set(k, (ticked.get(k) || 0) + 1);
    }
  }
  return next
    .split("\n")
    .map((line) => {
      const m = TASK.exec(line);
      if (!m || m[2] !== " ") return line;
      const k = taskKey(m[4]);
      const left = ticked.get(k) || 0;
      if (left === 0) return line;
      ticked.set(k, left - 1);
      return `${m[1]}x${m[3]}${m[4]}`;
    })
    .join("\n");
}

function taskKey(text) {
  return text.trim().replace(/\s+/g, " ");
}

// Pure: the key in a note's frontmatter text, or null.
function keyOf(text) {
  const { frontmatter } = splitFrontmatter(text);
  if (frontmatter === null) return null;
  for (const line of frontmatter.split("\n")) {
    if (!line.startsWith(`${KEY_PROP}:`)) continue;
    const raw = line.slice(KEY_PROP.length + 1).trim();
    try {
      return raw.startsWith('"') ? JSON.parse(raw) : raw.replace(/^'(.*)'$/, "$1");
    } catch (_) {
      return raw;
    }
  }
  return null;
}

module.exports = apply;
module.exports.carryTicks = carryTicks;
module.exports.dailyLink = dailyLink;
module.exports.findBlock = findBlock;
module.exports.firstText = firstText;
module.exports.keyOf = keyOf;
module.exports.mergePeople = mergePeople;
module.exports.mergeProperties = mergeProperties;
module.exports.upsert = upsert;
