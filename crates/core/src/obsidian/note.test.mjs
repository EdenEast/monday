// node --test crates/core/src/obsidian/note.test.mjs   (or: just test-obsidian-js)
//
// Behaviour of the script Monday runs inside Obsidian. `apply` is driven
// through a small in-memory stand-in for Obsidian's `app`, so these tests
// check what ends up in the note, not how the script gets there.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const note = createRequire(import.meta.url)("./note.js");

// ---------- a stand-in for Obsidian's app ----------

import { bodyOf, fakeApp, parseFm } from "./fake-app.mjs";

const block = (id, body) => ({
  begin: `<!-- monday:begin ${id} -->`,
  end: `<!-- monday:end ${id} -->`,
  text: `<!-- monday:begin ${id} -->\n${body}\n<!-- monday:end ${id} -->`,
});
const props = (over = {}) => ({ day: "2026-12-18", people: [], calendar_event: null, ...over });
const upsertPayload = (b, over = {}) => ({
  op: "upsert",
  key: "mn-1",
  path_hint: "calendar/meetings/Standup.md",
  properties: props(),
  block: b,
  ...over,
});
const keyed = (body, extra = "") => `---\nmonday-note: "mn-1"\n${extra}---\n${body}`;

// ---------- create ----------

test("create makes the note with the key, date link, people and a place to write", async () => {
  const app = fakeApp({}, { dailyNotes: { folder: "calendar/daily", format: "YYYY-MM-DD" } });
  const r = await note(app, {
    op: "create",
    key: "mn-1",
    path: "calendar/meetings/2026-12-18 1400 Standup.md",
    template: null,
    properties: props({ people: ["Ada Lovelace", "Bob"], calendar_event: "uid@1" }),
  });
  assert.deepEqual(r, { ok: true, path: "calendar/meetings/2026-12-18 1400 Standup.md", vault: "Work" });
  assert.equal(
    app.files.get("calendar/meetings/2026-12-18 1400 Standup.md"),
    [
      "---",
      'monday-note: "mn-1"',
      'date: "[[calendar/daily/2026-12-18]]"',
      "people:",
      '  - "[[Ada Lovelace]]"',
      '  - "[[Bob]]"',
      'calendar-event: "uid@1"',
      "---",
      "## Notes",
      "",
      "",
    ].join("\n"),
  );
  assert.ok(app.folders.has("calendar") && app.folders.has("calendar/meetings"));
});

test("create keeps the template's frontmatter and body, and adds no heading when it has one", async () => {
  const app = fakeApp();
  const template = "---\ntags: meeting\ndate: 2026-12-18\n---\n# Standup\n\n## Agenda\n- \n";
  await note(app, { op: "create", key: "mn-1", path: "m.md", template, properties: props() });
  assert.equal(
    app.files.get("m.md"),
    '---\ntags: meeting\ndate: 2026-12-18\nmonday-note: "mn-1"\n---\n# Standup\n\n## Agenda\n- \n',
  );
});

test("create run twice returns the same note and changes nothing (crash after create)", async () => {
  const app = fakeApp();
  const payload = { op: "create", key: "mn-1", path: "m.md", template: null, properties: props() };
  await note(app, payload);
  const first = app.files.get("m.md");
  const again = await note(app, payload);
  assert.deepEqual(again, { ok: true, path: "m.md", vault: "Work" });
  assert.equal(app.files.size, 1);
  assert.equal(app.files.get("m.md"), first);
});

test("create finds its note after the user renamed it, and makes no second one", async () => {
  const app = fakeApp({ "renamed.md": keyed("mine\n") });
  const r = await note(app, { op: "create", key: "mn-1", path: "m.md", template: null, properties: props() });
  assert.deepEqual(r, { ok: true, path: "renamed.md", vault: "Work" });
  assert.equal(app.files.has("m.md"), false);
});

test("create never overwrites a file the user made at that path", async () => {
  const app = fakeApp({ "m.md": "user text\n" });
  const r = await note(app, { op: "create", key: "mn-1", path: "m.md", template: null, properties: props() });
  assert.equal(r.ok, false);
  assert.equal(r.error, "path-taken");
  assert.equal(app.files.get("m.md"), "user text\n");
});

test("create uses an existing folder whatever its case, and takes the vault's spelling", async () => {
  // Windows: making "calendar" beside "Calendar" fails with "Folder already exists".
  const app = fakeApp({}, { folders: ["Calendar"] });
  const r = await note(app, { op: "create", key: "mn-1", path: "calendar/meetings/Standup.md", template: null, properties: props() });
  assert.deepEqual(r, { ok: true, path: "Calendar/meetings/Standup.md", vault: "Work" });
  assert.deepEqual([...app.folders], ["Calendar", "Calendar/meetings"]);
});

test("a user's file that differs only in case counts as taken", async () => {
  const app = fakeApp({ "Meetings/standup.md": "user text\n" }, { folders: ["Meetings"] });
  const r = await note(app, { op: "create", key: "mn-1", path: "meetings/Standup.md", template: null, properties: props() });
  assert.deepEqual(r, { ok: false, error: "path-taken", detail: "Meetings/Standup.md" });
  assert.equal(app.files.get("Meetings/standup.md"), "user text\n");
});

test("locate finds the note by key after a move, and changes nothing", async () => {
  const app = fakeApp({ "elsewhere/Renamed.md": keyed("notes\n") });
  const before = app.files.get("elsewhere/Renamed.md");
  const r = await note(app, { op: "locate", key: "mn-1", path_hint: "m.md" });
  assert.deepEqual(r, { ok: true, path: "elsewhere/Renamed.md", vault: "Work" });
  assert.equal(app.files.get("elsewhere/Renamed.md"), before);
  const gone = await note(fakeApp({}), { op: "locate", key: "mn-1", path_hint: "m.md" });
  assert.equal(gone.error, "note-gone");
});

// ---------- upsert ----------

test("upsert appends the block after the user's text, one blank line between", async () => {
  const path = "calendar/meetings/Standup.md";
  const app = fakeApp({ [path]: keyed("## Notes\nmy notes") });
  const r = await note(app, upsertPayload(block("mn-1/7", "- [ ] Send Bob the draft")));
  assert.equal(r.ok, true);
  assert.equal(
    bodyOf(app.files.get(path)),
    "## Notes\nmy notes\n\n<!-- monday:begin mn-1/7 -->\n- [ ] Send Bob the draft\n<!-- monday:end mn-1/7 -->\n",
  );
});

test("upsert replaces only its own block; text above, between and below stays byte for byte", async () => {
  const path = "calendar/meetings/Standup.md";
  const before = "my notes $& \\theta\n\n";
  const other = "<!-- monday:begin mn-1/8 -->\nother recording\n<!-- monday:end mn-1/8 -->\n";
  const after = "\nwritten below by the user\n";
  const old = block("mn-1/7", "old summary").text;
  const app = fakeApp({ [path]: keyed(before + old + "\n\n" + other + after) });
  await note(app, upsertPayload(block("mn-1/7", "new summary")));
  assert.equal(bodyOf(app.files.get(path)), before + block("mn-1/7", "new summary").text + "\n\n" + other + after);
});

test("a second recording's block goes after the first", async () => {
  const path = "calendar/meetings/Standup.md";
  const app = fakeApp({ [path]: keyed("notes\n") });
  await note(app, upsertPayload(block("mn-1/7", "first")));
  await note(app, upsertPayload(block("mn-1/9", "second")));
  const body = bodyOf(app.files.get(path));
  assert.ok(body.indexOf("first") < body.indexOf("second"));
  assert.equal(body.split("monday:begin").length - 1, 2);
});

test("upsert run twice leaves one block (a retry after a lost reply)", async () => {
  const path = "calendar/meetings/Standup.md";
  const app = fakeApp({ [path]: keyed("notes\n") });
  await note(app, upsertPayload(block("mn-1/7", "summary")));
  const once = app.files.get(path);
  await note(app, upsertPayload(block("mn-1/7", "summary")));
  assert.equal(app.files.get(path), once);
});

test("ticked tasks stay ticked when the block is rewritten; removed tasks are dropped", async () => {
  const path = "calendar/meetings/Standup.md";
  const old = block("mn-1/7", "- [x] Send  Bob the draft\n- [x] Book the room\n- [ ] Write the plan").text;
  const app = fakeApp({ [path]: keyed(`notes\n\n${old}\n`) });
  await note(app, upsertPayload(block("mn-1/7", "- [ ] Send Bob the draft\n- [ ] Write the plan\n- [ ] New task")));
  assert.match(
    bodyOf(app.files.get(path)),
    /- \[x\] Send Bob the draft\n- \[ \] Write the plan\n- \[ \] New task/,
  );
});

test("upsert merges people and keeps the user's properties", async () => {
  const path = "calendar/meetings/Standup.md";
  const app = fakeApp({
    [path]: '---\nmonday-note: "mn-1"\ndate: "[[2026-01-01]]"\npeople:\n  - "[[ada lovelace|Ada]]"\n  - "Carol"\n---\nnotes\n',
  });
  await note(app, upsertPayload(block("mn-1/7", "x"), { properties: props({ people: ["Ada Lovelace", "Bob"] }) }));
  const fm = parseFm(app.files.get(path));
  assert.equal(fm.date, "[[2026-01-01]]");
  assert.deepEqual(fm.people, ["[[ada lovelace|Ada]]", "Carol", "[[Bob]]"]);
});

test("upsert finds the note by key after a rename or move", async () => {
  const app = fakeApp({ "elsewhere/Renamed.md": keyed("notes\n") });
  const r = await note(app, upsertPayload(block("mn-1/7", "x")));
  assert.deepEqual(r, { ok: true, path: "elsewhere/Renamed.md", vault: "Work" });
});

test("upsert reports note-gone when no note carries the key", async () => {
  const app = fakeApp({ "calendar/meetings/Standup.md": "someone else's note\n" });
  const r = await note(app, upsertPayload(block("mn-1/7", "x")));
  assert.equal(r.error, "note-gone");
  assert.equal(app.files.get("calendar/meetings/Standup.md"), "someone else's note\n");
});

test("a damaged marker refuses the write and changes nothing, frontmatter included", async () => {
  const path = "calendar/meetings/Standup.md";
  const damaged = keyed("notes\n<!-- monday:begin mn-1/7 -->\nhalf a block, end marker deleted\n");
  const app = fakeApp({ [path]: damaged });
  const r = await note(app, upsertPayload(block("mn-1/7", "x"), { properties: props({ people: ["Bob"] }) }));
  assert.equal(r.error, "markers-damaged");
  assert.equal(app.files.get(path), damaged);
});

test("a duplicated block for one recording is refused as damaged", () => {
  const b = block("mn-1/7", "x");
  assert.deepEqual(note.upsert(`${b.text}\n${b.text}\n`, b), { error: "markers-damaged" });
  // A pasted begin marker with no end of its own.
  assert.deepEqual(note.upsert(`${b.begin}\n${b.text}\n`, b), { error: "markers-damaged" });
});

// ---------- pure helpers ----------

test("carryTicks counts duplicates: two ticked, three open → two ticked", () => {
  const prev = "- [x] Follow up\n- [x] Follow up";
  const next = "- [ ] Follow up\n- [ ] Follow up\n- [ ] Follow up";
  assert.equal(note.carryTicks(prev, next), "- [x] Follow up\n- [x] Follow up\n- [ ] Follow up");
});

test("carryTicks keeps other tick marks as ticked ([-], [/])", () => {
  assert.equal(note.carryTicks("- [-] Drop it", "- [ ] Drop it"), "- [x] Drop it");
});

test("dailyLink uses the vault's folder and format, with the core plugin's defaults", () => {
  const fmt = (f) => f.replace("YYYY", "2026").replace("MM", "12").replace("DD", "18");
  assert.equal(note.dailyLink({}, "2026-12-18", fmt), "[[2026-12-18]]");
  assert.equal(note.dailyLink({ folder: "/daily/", format: "DD.MM.YYYY" }, "2026-12-18", fmt), "[[daily/18.12.2026]]");
});

test("keyOf reads quoted and bare keys, and ignores notes without frontmatter", () => {
  assert.equal(note.keyOf('---\nmonday-note: "mn-1"\n---\n'), "mn-1");
  assert.equal(note.keyOf("---\nmonday-note: mn-2\n---\n"), "mn-2");
  assert.equal(note.keyOf("monday-note: mn-3\n"), null);
});
