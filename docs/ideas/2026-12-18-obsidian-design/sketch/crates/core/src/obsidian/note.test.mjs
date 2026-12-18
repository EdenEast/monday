// node --test crates/core/src/obsidian/note.test.mjs
// Behaviour checks for the in-app script's pure helpers.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const note = createRequire(import.meta.url)("./note.js");

const B = (body) => ({ begin: "<!-- monday:begin k/1 -->", end: "<!-- monday:end k/1 -->",
  text: `<!-- monday:begin k/1 -->\n${body}\n<!-- monday:end k/1 -->` });

test.todo("appends a block to a note with no trailing newline, one blank line between");
test.todo("replaces only its own block; text above, between and below is byte-identical");
test.todo("a second recording's block is appended after the first");
test.todo("carries a tick to a task with the same text (whitespace-insensitive)");
test.todo("two ticked tasks with the same text tick two, not three, in the new block (multiset)");
test.todo("two begin markers for one id → { error: 'markers-damaged' }, text unchanged");
test.todo("firstText merges Monday's properties into the template's frontmatter, keeps the body");
test.todo("firstText adds '## Notes' only when the template body has no heading");
test.todo("drops ticks for tasks no longer in the new block");
test.todo("one marker missing → { error: 'markers-damaged' }, text unchanged");
test.todo("content with '$&' and backslashes passes through unchanged");
test.todo("mergePeople keeps the user's entries first and dedupes without case");
