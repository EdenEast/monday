// Runs the real App against a mocked library to check the shell: modes that
// keep their state, notes that survive typing and undo, panels that move, a
// phone's drawers, swipes and Back, and finding settings.
// Uses an ephemeral port, without devices, models, or the user's data.
// STENNA_SHELL_SHOTS=<folder> also saves screenshots of each state.
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = (keys) => ({ keys, defaultKeys: keys, error: null, capturing: false });
const now = Date.now();
const item = (id, title, ago, state = { kind: 'ready' }) => ({ id, title, startedAt: now - ago * 3600000, length: 2468000, state, tags: id === 1 ? ['android'] : [] });
const today = new Date(); today.setHours(0, 0, 0, 0);
const event = (id, title, hour, day = 0) => { const at = new Date(today); at.setDate(at.getDate() + day); at.setHours(hour); return { id, title, startMs: at.getTime(), endMs: at.getTime() + 1800000 }; };
const events = [event('a', 'Roadmap sync', 9), event('b', 'Beta check-in', 15), event('c', 'Research debrief', 11, 1)];
let overview = {
  seq: 1, revision: 1, shown: 1,
  meetings: [item(1, 'Roadmap sync', 1), item(2, 'Weekly design crit', 3), item(3, 'Product planning', 26)],
  tags: [{ name: 'android', count: 1 }], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, cleanup: [{ id: 's1-mini', name: 'S1-mini', installed: false, followsInstructions: false, usedBy: [] }], inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true, usedBy: [] }], download: null, failed: null },
  update: { version: '0.1.0', supported: true, status: { kind: 'upToDate' }, banner: false, canRestart: true },
  problems: [], notice: null, playhead: null, writingNotes: [], notesFailure: null, dictating: null,
  dictations: [{ id: 1, at: now - 60000, text: 'Please move the beta to the first week of March.', heard: null, mode: 0, app: null, unwritten: null, again: null, pasted: 'sent' }, { id: 2, at: now - 600000, text: 'Thanks, I will check.', heard: null, mode: 0, app: null, unwritten: null, again: null, pasted: 'windowChanged' }],
  settings: { mobile: false, shortcuts: 'own', record: shortcut('Ctrl+Alt+R'), pause: shortcut('Ctrl+Alt+P'), mark: shortcut('Ctrl+Alt+M'), dictate: shortcut('Ctrl+Alt+D'), pasteLast: shortcut('Ctrl+Alt+V'), command: shortcut('Ctrl+Alt+C'), changeMode: shortcut('Ctrl+Alt+S'),
    chimes: true, consentReminder: true, checkUpdates: true, releaseWindowMemory: false, playbackSpeed: 100, mic: 'Jabra Evolve2', output: 'Realtek Audio', exportFolder: null,
    notes: { language: null, ollamaUrl: null, ollamaTo: 'thisDevice', autoNotes: false, template: 'default', templates: [] },
    calendar: { choice: 'file', configured: true, sourceLabel: 'work.ics', file: 'work.ics', hasUrl: false, urlHost: null, status: null, updatedAt: now, error: null, urlError: null, sourceSeq: 1, linksSeq: 1 },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { pasteWith: 'ctrlV', pasteApps: [], pasteSpace: true, pasteEnter: false, overlay: true, overlayAt: 'bottom',
      modes: [{ mode: { id: 0, name: 'Everyday', way: 'exact', style: { styling: 'formal', structure: 'prose', context: 'general' }, instructions: '', voice: null, language: { runsOn: 'device', model: 's1-mini', thinking: null } }, everyday: true, apps: [], to: 'thisDevice' }], keepPicked: false, commandModel: null, commandRecipient: 'thisDevice', recordInMeeting: false } }
};
const speakers = [
  { id: 1, label: 'Speaker 1', name: 'Priya Shah', givenName: 'Priya Shah', examples: [{ segment: 2, at: 859000, end: 865000 }] },
  { id: 2, label: 'Speaker 2', name: 'Speaker 2', givenName: null, examples: [{ segment: 3, at: 903000, end: 909000 }] }
];
const words = ["Let's start with the Android beta. How did the first tests go?", 'Recording works on the emulator. We still need to try a real phone.', 'I can lend you my mid-range phone for testing.'];
const rows = Array.from({ length: 40 }, (_, i) => ({ kind: 'line', id: i + 1, at: 852000 + i * 14000, dictation: false, text: words[i % 3],
  voice: i % 3 === 0 ? { kind: 'me' } : { kind: 'remote', speaker: i % 3 }, name: ['Me', 'Priya Shah', 'Speaker 2'][i % 3] }));
const notes = { author: 'Ollama', template: 'default', edited: false, sections: [
  { heading: 'Summary', tasks: false, items: [{ text: 'The Android beta is ready for a small round of device testing.', sources: [] }] },
  { heading: 'Decisions', tasks: false, items: [{ text: 'Start with the **internal team**.', sources: [2] }, { text: 'Fix recording issues before adding features.', sources: [30] }] },
  { heading: 'Next *steps*', tasks: true, items: [{ text: 'Test Bluetooth audio on two phones.', sources: [3] }] },
] };
const myNotes = { 1: 'Check how recording recovers after a call interruption.', 2: '', 3: '' };
const momentsByMeeting = { 1: [{ id: 101, at: 860000 }, { id: 102, at: 1280000 }], 2: [], 3: [] };
let nextMomentId = 200;
const given = { 1: 'Roadmap sync', 2: 'Weekly design crit', 3: 'Product planning' };
const calls = [];
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const handler of listeners.get('overview') ?? []) handler(overview);
}
window.shellTest = { calls, patch, overview: () => overview, myNotes, notes };
export const api = {
  overview: async () => overview,
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => ({ everyone: [{ name: 'Priya Shah', meetings: 1, last: now, speakers: [{ id: 1, name: 'Priya Shah' }] }], similar: [], unnamed: 1, unnamedMeetings: [1] }),
  person: async () => [{ meeting: overview.meetings[0], talk: 420000, actions: [], lines: [{ id: 2, at: 866000, text: words[1], before: null }] }],
  detail: async (id) => {
    const meetingMoments = [...(momentsByMeeting[id] ?? [])].sort((a, b) => a.at - b.at || a.id - b.id);
    const baseRows = id === 1 ? rows : [];
    const merged = [];
    let mi = 0;
    for (const row of baseRows) {
      while (mi < meetingMoments.length && meetingMoments[mi].at <= row.at) {
        merged.push({ kind: 'moment', id: meetingMoments[mi].id, at: meetingMoments[mi].at });
        mi++;
      }
      merged.push(row);
    }
    while (mi < meetingMoments.length) {
      merged.push({ kind: 'moment', id: meetingMoments[mi].id, at: meetingMoments[mi].at });
      mi++;
    }
    return { meeting: overview.meetings.find(m => m.id === id), givenTitle: given[id] ?? null, paused: 0, end: 1420000,
      speakers: id === 1 ? speakers : [], moments: meetingMoments, rows: merged, notes: id === 1 ? notes : null, myNotes: myNotes[id], staleLines: 0, speechModel: 'parakeet-v3', obsidian: null };
  },
  search: async (query) => ({ terms: [{ text: query, prefix: true }], meetings: [{ meeting: 1, hits: [{ segment: 2, at: 866000, snippet: 'Recording works on the emulator.' }, { segment: 32, at: 1286000, snippet: 'Recording works on the emulator.' }], notes: [] }] }),
  select: async (id) => {
    calls.push(['select', id]);
    const playhead = overview.playhead?.meeting === id ? overview.playhead : null;
    patch({ shown: id, playhead });
  },
  saveMyNotes: async (id, text) => { calls.push(['saveMyNotes', id, text]); myNotes[id] = text; },
  myNotesTyped: async (id) => { calls.push(['myNotesTyped', id]); },
  render: async (id, format) => { calls.push(['render', id, format, myNotes[id]]); return '# ' + id; },
  startDictation: async () => { calls.push(['startDictation']); patch({ dictating: { phase: 'listening', command: false, canCancel: true } }); },
  finishDictation: async () => { calls.push(['finishDictation']); patch({ dictating: { phase: 'writing', command: false, canCancel: true } }); },
  cancelDictation: async () => { calls.push(['cancelDictation']); patch({ dictating: null }); },
  renameMeeting: async (id, title) => { calls.push(['renameMeeting', id, title]); given[id] = title; patch({ meetings: overview.meetings.map(m => m.id === id ? { ...m, title } : m), revision: overview.revision + 1 }); },
  startRecording: async () => api.startRecordingForEvent(null),
  startRecordingForEvent: async (title) => {
    calls.push(['startRecording', title]); myNotes[4] = ''; given[4] = title;
    patch({ shown: 4, revision: overview.revision + 1, meetings: [item(4, title ?? 'Meeting 4', 0, { kind: 'recording' }), ...overview.meetings],
      recording: { meeting: 4, recorded: 0, paused: false, remind: true, calendarEventId: null } });
  },
  pauseRecording: async () => patch({ recording: { ...overview.recording, paused: true } }),
  resumeRecording: async () => patch({ recording: { ...overview.recording, paused: false } }),
  markMoment: async () => {
    calls.push(['markMoment']);
    if (!overview.recording) return;
    const id = overview.recording.meeting;
    const list = momentsByMeeting[id] ?? (momentsByMeeting[id] = []);
    list.push({ id: nextMomentId++, at: overview.recording.recorded });
    patch({ revision: overview.revision + 1 });
  },
  addMoment: async (meeting, at) => {
    calls.push(['addMoment', meeting, at]);
    const list = momentsByMeeting[meeting] ?? (momentsByMeeting[meeting] = []);
    list.push({ id: nextMomentId++, at });
    patch({ revision: overview.revision + 1 });
  },
  deleteMoment: async (momentId) => {
    calls.push(['deleteMoment', momentId]);
    for (const list of Object.values(momentsByMeeting)) {
      const idx = list.findIndex((m) => m.id === momentId);
      if (idx >= 0) list.splice(idx, 1);
    }
    patch({ revision: overview.revision + 1 });
  },
  stopRecording: async () => patch({ recording: null, revision: overview.revision + 1, meetings: overview.meetings.map(m => m.id === 4 ? { ...m, state: { kind: 'ready' } } : m) }),
  seek: async (meeting, at, playing) => { calls.push(['seek', meeting, at, playing]); patch({ playhead: { meeting, at, playing, example: null } }); },
  pausePlayback: async () => patch({ playhead: { ...overview.playhead, playing: false } }),
  stopPlayback: async () => patch({ playhead: null }),
  changeSetting: async (change) => { calls.push(['changeSetting', change]); },
  checkForUpdates: async () => { calls.push(['checkForUpdates']); },
  installUpdate: async () => { calls.push(['installUpdate']); },
  dismissUpdate: async () => { calls.push(['dismissUpdate']); patch({ update: { ...overview.update, banner: false } }); },
  openReleases: async () => { calls.push(['openReleases']); },
  calendarEvents: async (from, to) => ({ events: events.filter(e => e.startMs >= from && e.startMs < to), updatedAt: now, error: null, eventMeetings: {}, eventNotes: {} }),
  refreshCalendar: async () => 0,
  openApps: async () => [],
  harnesses: async () => [],
  ollamaModels: async () => [],
  wordRules: async () => [],
  obsidianTemplates: async () => [],
  templateText: async () => ({ name: 'Default', prompt: 'Write notes.' }),
  writeNotes: async (id, choice, template) => { calls.push(['writeNotes', id, choice, template]); },
  devices: async () => ({ inputs: ['Jabra Evolve2'], outputs: ['Realtek Audio'] }),
};
export function on(name, handler) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(handler);
  return { ready: Promise.resolve(), stop: () => listeners.get(name).delete(handler) };
}
`;

const root = path.resolve(import.meta.dirname, "..");
const shots = process.env.STENNA_SHELL_SHOTS;
const server = await createServer({ root, configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  const open = async (options) => {
    const page = await browser.newPage(options);
    page.setDefaultTimeout(5000);
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => { if (message.type() === "error") errors.push(message.text()); });
    await page.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
    await page.goto(server.resolvedUrls.local[0]);
    await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
    return page;
  };
  const errors = [];
  const shot = async (page, name) => { if (shots) await page.screenshot({ path: path.join(shots, `${name}.png`), animations: "disabled" }); };
  const mode = (page, name) => page.getByRole("tab", { name, exact: true }).click();
  const focused = (locator) => locator.evaluate((el) => el === document.activeElement);
  const noteText = (locator) => locator.evaluate((el) => el.innerText.replace(/\r/g, "").trimEnd());
  const calls = (page, name) => page.evaluate((name) => window.shellTest.calls.filter(([call]) => call === name), name);
  const fits = async (page) => assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "No sideways scroll");

  /* ---------- desktop ---------- */
  const page = await open({ viewport: { width: 1280, height: 860 } });
  const notes = page.getByRole("textbox", { name: "My notes" });
  const transcript = page.getByRole("complementary", { name: "Transcript" });
  const speakers = page.getByRole("complementary", { name: "Speakers" });
  await transcript.waitFor();
  await shot(page, "desk-light");
  // The summary is Markdown, in the same live preview as My notes: marks hidden, tasks shown but not ticked here.
  const summaryView = page.locator(".summary-view");
  await summaryView.locator(".cm-md-strong", { hasText: "internal team" }).waitFor();
  assert.ok(!(await summaryView.innerText()).includes("**"), "The summary hides Markdown marks");
  assert.ok(await summaryView.locator(".cm-md-checkbox").isDisabled(), "A task in the summary cannot be ticked");
  assert.ok((await summaryView.innerText()).includes("Next *steps*"), "A heading from a template shows literally, with no backslash");

  // Typing is stored, and a mode change, a stored copy coming back and undo all leave the text box alone.
  await notes.click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" Ask Priya.");
  await page.waitForFunction(() => window.shellTest.calls.some(([name]) => name === "saveMyNotes"));
  assert.equal((await calls(page, "saveMyNotes")).at(-1)[2], "Check how recording recovers after a call interruption. Ask Priya.");
  await page.evaluate(() => window.shellTest.patch({ revision: 2 }));
  await mode(page, "Dictation");
  // Dictation has its own sidebar, without the meetings.
  await page.getByRole("complementary", { name: "Recent dictations" }).getByText("Please move the beta").waitFor();
  assert.equal(await page.getByRole("complementary", { name: "Meetings" }).count(), 0);
  await shot(page, "desk-dictation");
  // Dictation starts, finishes and cancels from the window, and the cursor stays where the text will go.
  const practice = page.getByRole("textbox", { name: "Practise here" });
  const dictating = page.getByRole("group", { name: "Dictation controls" });
  const startDictation = page.getByRole("button", { name: "Start dictation" });
  await startDictation.click();
  await dictating.getByText("Dictating").waitFor();
  assert.ok(await focused(practice), "The cursor is in the box");
  assert.ok(await startDictation.isDisabled(), "Only one dictation at a time");
  await shot(page, "desk-dictating");
  await dictating.getByRole("button", { name: "Finish" }).click();
  await dictating.getByText("Writing your words…").waitFor();
  assert.ok(await focused(practice), "Finish leaves the cursor in the box");
  assert.equal(await dictating.getByRole("button", { name: "Finish" }).count(), 0);
  await page.evaluate(() => window.shellTest.patch({ dictating: null }));
  await startDictation.click();
  await dictating.getByRole("button", { name: "Finish" }).focus();
  await page.keyboard.press("Enter");
  assert.ok(await focused(practice), "Finishing with the keyboard goes back to the box");
  await page.evaluate(() => window.shellTest.patch({ dictating: { phase: "listening", command: false, canCancel: true } }));
  await dictating.getByRole("button", { name: "Cancel" }).click();
  await dictating.waitFor({ state: "detached" });
  assert.deepEqual((await page.evaluate(() => window.shellTest.calls.map(([name]) => name))).filter((name) => /Dictation$/.test(name)),
    ["startDictation", "finishDictation", "startDictation", "finishDictation", "cancelDictation"]);
  await mode(page, "People"); await page.getByRole("button", { name: /^Priya Shah/ }).click(); await page.getByRole("heading", { name: "Priya Shah" }).waitFor(); await shot(page, "desk-people");
  await mode(page, "Calendar"); await page.getByRole("heading", { level: 1 }).waitFor(); await page.getByText("Beta check-in").first().waitFor(); await shot(page, "desk-calendar");
  // A long date stays inside its pane, beside the details.
  assert.ok(await page.locator(".cal-hd").evaluate((el) => el.scrollWidth <= el.clientWidth), "The calendar heading fits its pane");
  await mode(page, "Meetings");
  await notes.focus();
  await page.keyboard.press("Control+z");
  assert.ok(!(await noteText(notes)).endsWith("Ask Priya."), "Undo works after leaving and coming back");
  // A copy made straight after typing has the new words.
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" Ask Sam.");
  await page.getByRole("button", { name: "Copy", exact: true }).click();
  await page.waitForFunction(() => window.shellTest.calls.some(([name]) => name === "render"));
  assert.ok((await calls(page, "render")).at(-1)[3].endsWith("Ask Sam."));
  // Leaving the box tells Stenna once. Leaving it again unchanged does not.
  const told = (await calls(page, "myNotesTyped")).length;
  await notes.focus();
  await notes.blur();
  assert.equal((await calls(page, "myNotesTyped")).length, told);

  // Obsidian-style Live Preview hides syntax away from the cursor, reveals it on the active item,
  // toggles task checkboxes in place, and switches cleanly to Source Mode and back.
  const sampleMd = [
    "## Action items ##",
    "Check **bold**, *italic*, ~~old~~, ==key==, `cmd`, [docs](https://example.com), <https://stenna.test>, and <notes@example.com>.",
    "- Plain bullet",
    "- [ ] Follow up with Priya",
    "> Quoted note",
    "```ts",
    "const ready = true;",
    "```",
    "",
    "---",
  ].join("\n");
  await notes.click();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText(sampleMd);
  await notes.blur();
  await page.locator(".my-notes .note-box .cm-md-hr").waitFor();
  const previewText = await noteText(notes);
  assert.ok(!previewText.includes("##"), "Opening and closing heading syntax are hidden in Live Preview");
  assert.ok(!previewText.includes("**"), "Bold syntax is hidden in Live Preview");
  assert.ok(!previewText.includes("https://example.com"), "Link URL is hidden in Live Preview");
  assert.ok(!previewText.includes("<https://stenna.test>") && previewText.includes("https://stenna.test"), "Angle-bracket autolink hides brackets");
  assert.equal(await page.locator(".note-box [data-href='https://stenna.test']").count(), 1, "Angle-bracket autolink exposes clean href");
  assert.equal(await page.locator(".note-box [data-href='mailto:notes@example.com']").count(), 1, "Email autolink uses mailto href");
  assert.ok(!previewText.includes("```"), "Fenced code markers are hidden in Live Preview");
  assert.equal(await page.locator(".my-notes .note-box .cm-md-bullet").count(), 1, "Bullet list renders bullet widget");
  assert.equal(await page.locator(".my-notes .note-box .cm-md-hr").count(), 1, "Horizontal rule renders hr widget");
  const checkbox = page.locator(".my-notes .note-box .cm-md-checkbox");
  assert.equal(await checkbox.count(), 1, "Task list renders checkbox widget");
  assert.equal(await checkbox.isChecked(), false);
  await shot(page, "desk-notes-preview");

  // Clicking the checkbox while blurred updates the Markdown and notifies leave-and-save.
  const toldBeforeCheck = (await calls(page, "myNotesTyped")).length;
  await checkbox.click();
  assert.equal(await checkbox.isChecked(), true);
  await page.waitForFunction((before) => {
    const saves = window.shellTest.calls.filter(([name]) => name === "saveMyNotes");
    const leaves = window.shellTest.calls.filter(([name]) => name === "myNotesTyped");
    return saves.at(-1)?.[2]?.includes("- [x] Follow up with Priya") && leaves.length > before;
  }, toldBeforeCheck);

  // Moving the cursor onto the heading reveals only that line's syntax while other items stay rendered.
  await page.locator(".my-notes .note-box .cm-md-h2").click();
  assert.ok((await noteText(notes)).includes("## Action items ##"), "Heading syntax reveals when cursor is on the line");
  assert.ok(!(await noteText(notes)).includes("**bold**"), "Bold on another line stays rendered");
  await shot(page, "desk-notes-cursor");

  // Source Mode toggle shows all raw Markdown and switches back to Live Preview cleanly.
  const sourceToggle = page.getByRole("button", { name: "Source" });
  assert.equal(await sourceToggle.getAttribute("aria-pressed"), "false");
  await sourceToggle.click();
  assert.equal(await sourceToggle.getAttribute("aria-pressed"), "true");
  assert.equal(await checkbox.count(), 0, "Source Mode hides preview widgets");
  const sourceText = await noteText(notes);
  assert.ok(sourceText.includes("## Action items ##") && sourceText.includes("**bold**") && sourceText.includes("- [x] Follow up with Priya") && sourceText.includes("https://example.com") && sourceText.includes("```ts"),
    "Source Mode shows full raw Markdown");
  await shot(page, "desk-notes-source");
  await sourceToggle.click();
  assert.equal(await sourceToggle.getAttribute("aria-pressed"), "false");
  await notes.blur();
  assert.equal(await checkbox.count(), 1, "Switching back restores Live Preview");
  // An unclosed fenced code block keeps its last code line visible when blurred.
  await notes.click();
  await page.keyboard.press("Control+a");
  await page.keyboard.insertText("```ts\nconst kept = 42;");
  await notes.blur();
  await page.locator(".my-notes .note-box .cm-md-fence-collapsed").waitFor({ state: "attached" });
  assert.ok((await noteText(notes)).includes("const kept = 42;"), "Unclosed fenced code block keeps code visible");

  // Typing `@` opens an autocomplete list of people in the meeting that filters and inserts a linked mention.
  await notes.click();
  await page.keyboard.press("Control+a");
  await page.keyboard.type("Follow up with @");
  const menu = page.locator(".cm-tooltip-autocomplete");
  await menu.waitFor();
  assert.ok(await menu.getByRole("option", { name: /Priya Shah/ }).isVisible(), "Autocomplete lists meeting speaker Priya Shah");
  assert.ok(await menu.getByRole("option", { name: /Speaker 2/ }).isVisible(), "Autocomplete lists Speaker 2");
  await shot(page, "desk-notes-mention-menu");
  await page.keyboard.type("pri");
  assert.equal(await menu.getByRole("option").count(), 1, "Typing filters the autocomplete list");
  await page.keyboard.press("Enter");
  await menu.waitFor({ state: "hidden" });
  assert.equal(await noteText(notes), "Follow up with @Priya Shah");
  await notes.blur();
  const mention = page.locator(".my-notes .note-box .cm-md-mention[data-person='Priya Shah']");
  await mention.waitFor();
  await shot(page, "desk-notes-mention-rendered");
  // Ctrl+Clicking a linked person opens their page in People.
  await mention.click({ modifiers: ["Control"] });
  await page.getByRole("heading", { name: "Priya Shah", exact: true }).waitFor();
  await mode(page, "Meetings");

  // The theme changes from the ribbon, and changes back.
  const themed = () => page.evaluate(() => document.documentElement.dataset.theme);
  await page.getByRole("button", { name: "Use dark theme" }).click();
  assert.equal(await themed(), "dark");
  await page.getByRole("button", { name: "Use light theme" }).click();
  assert.equal(await themed(), "light");

  // Panels move between the sides, and the choice is kept.
  await page.getByRole("button", { name: "Move Transcript" }).click();
  await page.getByRole("menuitem", { name: "Move to the left sidebar" }).click();
  const note = await page.locator(".main-col:visible").boundingBox();
  assert.ok((await transcript.boundingBox()).x < note.x, "Transcript is left of the note");
  await speakers.waitFor();
  assert.ok((await speakers.boundingBox()).x > note.x, "Speakers stays on the right");
  await shot(page, "desk-moved");
  await page.reload();
  await transcript.waitFor();
  assert.equal(await transcript.getAttribute("data-side"), "left");
  await page.getByRole("button", { name: "Move Transcript" }).click();
  await page.getByRole("menuitem", { name: "Reset panels" }).click();
  await page.getByRole("button", { name: "Hide right sidebar" }).click();
  await transcript.waitFor({ state: "hidden" });
  // A note's source opens the transcript at its line.
  await page.getByRole("button", { name: /^Show transcript at 0:20:58/ }).click();
  await page.locator('.line[data-segment="30"]').waitFor();
  assert.ok(await page.locator('.line[data-segment="30"]').evaluate((el) => {
    const line = el.getBoundingClientRect(), box = el.closest(".transcript").getBoundingClientRect();
    return line.top >= box.top && line.bottom <= box.bottom;
  }), "The cited line is in view");
  await page.getByRole("button", { name: "Hide left sidebar" }).click();
  await page.getByRole("complementary", { name: "Meetings" }).waitFor({ state: "hidden" });
  await page.getByRole("button", { name: "Show left sidebar" }).click();

  // What is prepared moves into the meeting when recording starts.
  await page.getByRole("button", { name: "New meeting" }).click();
  await page.getByRole("textbox", { name: "Title of the next meeting" }).fill("Beta planning");
  const prepNotes = page.getByRole("textbox", { name: "Notes for the next meeting" });
  await prepNotes.click();
  await page.keyboard.insertText("Agenda: phones");
  await shot(page, "desk-prepare");
  await page.reload();
  await page.getByRole("button", { name: "New meeting" }).click();
  assert.equal(await noteText(prepNotes), "Agenda: phones");
  await page.getByRole("button", { name: "Start recording", exact: true }).first().click();
  await page.getByRole("heading", { name: "Beta planning", exact: true }).waitFor();
  assert.equal(await noteText(notes), "Agenda: phones");
  assert.deepEqual((await calls(page, "startRecording")).at(-1), ["startRecording", "Beta planning"]);
  // Dictating in a meeting writes into its notes, with both strips in reach.
  await page.getByRole("button", { name: "Start dictation" }).click();
  assert.ok(await focused(notes));
  assert.equal(await notes.evaluate(() => window.getSelection()?.focusOffset), "Agenda: phones".length);
  await page.getByRole("group", { name: "Recording controls" }).getByRole("button", { name: "Pause" }).waitFor();
  await shot(page, "desk-recording");
  await dictating.getByRole("button", { name: "Cancel" }).click();
  // The recording can be paused from any mode, and dictation stays available.
  await mode(page, "Dictation");
  const strip = page.getByRole("group", { name: "Recording controls" });
  await strip.getByRole("button", { name: "Pause" }).click();
  await strip.getByText(/Paused/).waitFor();
  await strip.getByRole("button", { name: "Resume" }).click();
  await strip.getByRole("button", { name: "Stop" }).click();
  await strip.waitFor({ state: "detached" });

  // Settings open on Appearance.
  await page.keyboard.press("Control+,");
  const settings = page.getByRole("dialog");
  await settings.getByRole("heading", { name: "Appearance", exact: true }).waitFor();
  assert.deepEqual(
    await settings.getByRole("group", { name: "Light or dark" }).getByRole("button").allInnerTexts(),
    ["Match system", "Dark", "Light"],
  );
  await shot(page, "desk-settings");
  await settings.getByRole("textbox", { name: "Search settings" }).fill("overlay");
  assert.deepEqual(await settings.getByRole("navigation").getByRole("button").allInnerTexts(), ["Dictation\nShow the overlay"]);
  await settings.getByRole("button", { name: "Dictation", exact: true }).click();
  await settings.getByRole("heading", { name: "Dictation", exact: true }).waitFor();
  await shot(page, "desk-settings-dictation");

  // Updates: Settings says which version this is, and checks when asked.
  await settings.getByRole("textbox", { name: "Search settings" }).fill("");
  await settings.getByRole("button", { name: "Updates", exact: true }).click();
  await settings.getByRole("heading", { name: "Updates", exact: true }).waitFor();
  await settings.getByText("This is Stenna 0.1.0.").waitFor();
  await settings.getByText("Stenna is up to date").waitFor();
  await shot(page, "desk-settings-updates");
  await settings.getByRole("button", { name: "Check now" }).click();
  assert.ok(await page.evaluate(() => window.shellTest.calls.some((c) => c[0] === "checkForUpdates")), "Check now asks Rust to check");

  // Models are managed here, not picked: each row says what uses it, and only the others can be deleted.
  await page.evaluate(() => {
    const { models } = window.shellTest.overview();
    const about = "When to pick this model.";
    const file = { about, languages: "English", credit: "", brief: "What it is good for.", tags: ["Fast"], recommended: false };
    const speech = [{ ...file, id: "parakeet-v3", name: "Parakeet", installed: true, usedBy: [], size: 670_000_000, recommended: true }];
    const cleanup = [["s1-mini", "S1-mini", true, ["Everyday", "Chat"]], ["qwen2b", "Qwen 3.5 2B", true, []], ["qwen4b", "Qwen 3.5 4B", false, []]]
      .map(([id, name, installed, usedBy]) => ({ ...file, id, name, installed, usedBy, commandMode: id === "s1-mini", followsInstructions: id !== "s1-mini", size: id === "qwen4b" ? 2_740_937_888 : 484_219_808 }));
    window.shellTest.patch({ models: { ...models, speech, cleanup } });
  });
  await settings.getByRole("textbox", { name: "Search settings" }).fill("");
  await settings.getByRole("button", { name: "Models", exact: true }).click();
  const row = (name) => settings.locator(".model-row").filter({ hasText: name });
  // Voice opens first, under what the models take up.
  await settings.getByText("3 installed · 1.6 GB · 484 MB not in use").waitFor();
  await settings.getByRole("button", { name: /^Parakeet/ }).click();
  assert.deepEqual(await settings.getByRole("list", { name: "Uses of Parakeet" }).getByRole("listitem").allInnerTexts(), ["Meetings"]);
  // Installed models come before the ones to download.
  await settings.getByRole("group", { name: "Model lists" }).getByRole("button", { name: /Language/ }).click();
  assert.deepEqual(await settings.locator(".model-group").evaluateAll((groups) => groups.map((group) => group.ariaLabel)), ["Installed", "Available to download"]);
  await row("S1-mini").getByText("In use").waitFor();
  assert.equal(await row("S1-mini").getByRole("button", { name: /^Delete/ }).count(), 0);
  // Opening a row says what it is for and what uses it.
  await settings.getByRole("button", { name: /^S1-mini/ }).click();
  assert.deepEqual(await settings.getByRole("list", { name: "Uses of S1-mini" }).getByRole("listitem").allInnerTexts(),
    ["Dictation · Everyday", "Dictation · Chat", "Command mode"]);
  await row("S1-mini").getByText("484 MB", { exact: true }).waitFor();
  // The rest can be downloaded.
  await row("Qwen 3.5 4B").getByText("2.7 GB", { exact: true }).waitFor();
  await row("Qwen 3.5 4B").getByRole("button", { name: "Download Qwen 3.5 4B" }).waitFor();
  await row("Qwen 3.5 2B").getByRole("button", { name: "Delete Qwen 3.5 2B" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Cancel" }).click();
  // Nothing on this page picks a model.
  assert.equal(await settings.getByRole("radio").count(), 0);
  await shot(page, "desk-settings-models");
  await settings.getByRole("button", { name: "Performance", exact: true }).click();
  const releaseToggle = settings.getByRole("switch", { name: "Release window memory when closed" });
  assert.equal(await releaseToggle.getAttribute("aria-checked"), "false");
  await releaseToggle.click();
  assert.deepEqual((await calls(page, "changeSetting")).at(-1), ["changeSetting", { kind: "releaseWindowMemory", on: true }]);
  // Gemini writes the summary, and says that Antigravity keeps a copy of the transcript.
  const notesBefore = await page.evaluate(() => window.shellTest.overview().settings.notes);
  await page.keyboard.press("Escape");
  await settings.waitFor({ state: "detached" });
  await page.evaluate(() => {
    const { settings } = window.shellTest.overview();
    const language = { runsOn: "gemini", model: "gemini-helium-low", thinking: null };
    window.shellTest.patch({ settings: { ...settings, notes: { ...settings.notes, language } } });
  });
  await mode(page, "Meetings");
  await page.getByRole("option", { name: /Roadmap sync/ }).click();
  const written = page.getByRole("region", { name: "Meeting notes" });
  // Notes that were edited say so before they are replaced.
  const editNotes = (edited) => page.evaluate((edited) => {
    window.shellTest.notes.edited = edited;
    window.shellTest.patch({ revision: window.shellTest.overview().revision + 1 });
  }, edited);
  await editNotes(true);
  await written.getByText("edited").first().waitFor();
  await written.getByRole("button", { name: "Rewrite summary…" }).click();
  const summary = page.getByRole("alertdialog");
  await summary.getByText(/Sends the transcript .* to Google\..*Antigravity keeps a copy of the transcript/).waitFor();
  await summary.getByText(/with your edits/).waitFor();
  await summary.getByRole("button", { name: "Send to Gemini" }).click();
  assert.deepEqual((await calls(page, "writeNotes")).at(-1)?.slice(1, 3),
    [1, { runsOn: "gemini", model: "gemini-helium-low", thinking: null }]);
  await editNotes(false);
  await page.evaluate((notes) => {
    const { settings } = window.shellTest.overview();
    window.shellTest.patch({ settings: { ...settings, notes } });
  }, notesBefore);

  // A narrow window shows one area at a time.
  await page.setViewportSize({ width: 820, height: 800 });
  await page.getByRole("group", { name: "Areas" }).getByRole("button", { name: "Transcript" }).click();
  await transcript.waitFor();
  assert.equal(await notes.isVisible(), false);
  await fits(page);
  await shot(page, "compact-transcript");
  await page.getByRole("group", { name: "Areas" }).getByRole("button", { name: "Note" }).click();
  await notes.waitFor();
  await shot(page, "compact-note");
  // A desktop window as narrow as a phone keeps the calendar usable.
  await page.setViewportSize({ width: 420, height: 800 });
  await mode(page, "Calendar");
  for (const view of ["Week", "Month", "Day"]) {
    await page.getByRole("group", { name: "Calendar view" }).getByRole("button", { name: view }).click();
    await fits(page);
    await shot(page, `narrow-${view.toLowerCase()}`);
  }
  // Without a calendar, the days show the meetings recorded on them.
  await page.evaluate(() => {
    const { settings } = window.shellTest.overview();
    window.shellTest.patch({ settings: { ...settings, calendar: { ...settings.calendar, configured: false, choice: "off" } } });
  });
  await page.getByRole("button", { name: "Connect a calendar" }).waitFor();
  await fits(page);
  await mode(page, "Meetings");
  await page.evaluate(() => window.shellTest.patch({ shown: 1 }));
  await page.setViewportSize({ width: 1280, height: 860 });
  await page.getByRole("button", { name: "Use dark theme" }).click();
  await shot(page, "desk-dark");
  await page.close();

  /* ---------- phone ---------- */
  const context = await browser.newContext({ viewport: { width: 390, height: 820 }, hasTouch: true, isMobile: true, colorScheme: "dark" });
  const phone = await context.newPage();
  phone.setDefaultTimeout(5000);
  phone.on("pageerror", (error) => errors.push(error.message));
  await phone.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript",
    body: mockApi.replace("mobile: false", "mobile: true").replace("shortcuts: 'own'", "shortcuts: 'external'")
      .replace("choice: 'file', configured: true", "choice: 'off', configured: false") }));
  await phone.goto(server.resolvedUrls.local[0]);
  await phone.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  const touch = await context.newCDPSession(phone);
  const swipe = async (from, to, y = 400, dy = 0) => {
    const at = (x, y) => [{ x, y }];
    await touch.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(from, y) });
    for (let step = 1; step <= 6; step++) {
      await touch.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: at(from + ((to - from) * step) / 6, y + (dy * step) / 6) });
    }
    await touch.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  const back = () => phone.evaluate(() => window.__stennaBack());
  const list = phone.getByRole("complementary", { name: "Meetings" });
  const said = phone.getByRole("complementary", { name: "Transcript" });
  const myNotes = phone.getByRole("textbox", { name: "My notes" });
  await shot(phone, "phone-note");
  await fits(phone);

  // Swiping right opens the left drawer, and left the right one. Up and down only scrolls.
  await swipe(120, 320);
  await list.waitFor();
  assert.ok(await focused(phone.getByRole("button", { name: "Close Meetings" })));
  await shot(phone, "phone-drawer");
  // The drawer carries the logo and the theme, which the phone's ribbon has no room for.
  await list.getByText("Stenna", { exact: true }).waitFor();
  await list.getByRole("button", { name: "Use light theme" }).click();
  assert.equal(await phone.evaluate(() => document.documentElement.dataset.theme), "light");
  await list.getByRole("button", { name: "Use dark theme" }).click();
  await swipe(300, 80);
  await list.waitFor({ state: "hidden" });
  await swipe(300, 80);
  await said.waitFor();
  await shot(phone, "phone-transcript");
  assert.equal(await back(), true);
  await said.waitFor({ state: "hidden" });
  await swipe(200, 260, 200, 300);
  assert.equal(await list.isVisible(), false);

  // Back from a link restores the meeting, open panel, and playback position paused.
  await phone.evaluate(() => window.shellTest.patch({ playhead: { meeting: 1, at: 895000, playing: true, example: null } }));
  await phone.locator(".mh-people-btn").click();
  const phoneSpeakers = phone.getByRole("complementary", { name: "Speakers" });
  await phoneSpeakers.waitFor();
  await phoneSpeakers.getByRole("button", { name: "Examples for Priya Shah" }).click();
  await phoneSpeakers.getByRole("button", { name: /Meetings labelled Priya Shah/ }).click();
  await phone.getByRole("heading", { name: "Priya Shah", exact: true }).waitFor();
  assert.equal(await back(), true);
  await phone.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  await phoneSpeakers.waitFor();
  assert.deepEqual((await calls(phone, "seek")).at(-1), ["seek", 1, 895000, false]);
  assert.equal(await back(), true);
  await phoneSpeakers.waitFor({ state: "hidden" });

  // Swiping on the playback slider or participant row does not open a drawer.
  const scrub = await phone.locator(".player-bar .scrub").boundingBox();
  await swipe(scrub.x + 10, scrub.x + scrub.width - 10, scrub.y + scrub.height / 2);
  assert.equal(await list.isVisible(), false);
  const peopleRow = await phone.locator(".mh-people").boundingBox();
  await swipe(peopleRow.x + 10, peopleRow.x + 180, peopleRow.y + peopleRow.height / 2);
  assert.equal(await list.isVisible(), false);
  await phone.evaluate(() => window.shellTest.patch({ playhead: null }));

  // Back from a meeting's source returns to the same place in the note.
  const scroll = phone.locator(".note-scroll:visible");
  await scroll.evaluate((el) => { el.scrollTop = 120; });
  const before = await scroll.evaluate((el) => el.scrollTop);
  await phone.getByRole("button", { name: "Show Meetings" }).click();
  await list.waitFor();
  await phone.locator(".scrim").click({ position: { x: 375, y: 400 } });
  await list.waitFor({ state: "hidden" });
  assert.equal(await scroll.evaluate((el) => el.scrollTop), before);

  // The transcript can sit below the note, which then stays usable.
  await phone.locator(".main-col:visible").getByRole("button", { name: /Transcript/ }).click();
  await phone.getByRole("button", { name: "Show below the note" }).click();
  const [above, below] = [await scroll.boundingBox(), await said.boundingBox()];
  assert.ok(below.y >= above.y + above.height - 1, "The transcript is below the note");
  await shot(phone, "phone-below");
  await phone.getByRole("button", { name: "Show beside the note" }).click();
  await back();

  // Typing swaps the modes for formatting, swipes are left to the text, and formatting can be undone.
  await myNotes.click();
  const tools = phone.getByRole("toolbar", { name: "Formatting" });
  await tools.waitFor();
  assert.equal(await phone.getByRole("tablist", { name: "Modes" }).isVisible(), false);
  await shot(phone, "phone-typing");
  await swipe(120, 320, 300);
  assert.equal(await list.isVisible(), false);
  const text = await noteText(myNotes);
  await tools.getByRole("button", { name: "Task" }).click();
  assert.equal(await noteText(myNotes), `- [ ] ${text}`);
  assert.ok(await focused(myNotes));
  await phone.keyboard.press("Control+z");
  assert.equal(await noteText(myNotes), text);
  await tools.getByRole("button", { name: "Done" }).click();
  await tools.waitFor({ state: "hidden" });

  // Every control in the bars is big enough to touch.
  for (const button of await phone.locator(".mainbar button:visible, .ribbon button:visible, .note-acts button:visible").all()) {
    const size = await button.boundingBox();
    assert.ok(size.width >= 44 && size.height >= 44, `${await button.innerText()} is ${size.width}×${size.height}`);
  }

  // Settings: the list, a category, and Back one step at a time.
  await phone.getByRole("button", { name: "Show Meetings" }).click();
  await list.getByRole("button", { name: "Settings" }).click();
  const options = phone.getByRole("dialog");
  await options.getByRole("button", { name: "Reading", exact: true }).waitFor();
  await shot(phone, "phone-settings");
  await options.getByRole("button", { name: "Reading", exact: true }).click();
  await options.getByRole("heading", { name: "Reading", exact: true }).waitFor();
  await shot(phone, "phone-settings-reading");
  assert.equal(await back(), true);
  await options.getByRole("textbox", { name: "Search settings" }).waitFor();
  assert.ok(await focused(options.getByRole("button", { name: "Reading", exact: true })));
  await options.getByRole("button", { name: "Recording", exact: true }).click();
  await options.getByRole("heading", { name: "Recording", exact: true }).waitFor();
  await swipe(120, 320);
  await options.getByRole("textbox", { name: "Search settings" }).waitFor();
  assert.equal(await back(), true);
  await options.waitFor({ state: "detached" });
  if (await list.isVisible()) await back();
  assert.equal(await back(), false);

  // A phone hides the Dictation mode, leaving Meetings, People and Calendar.
  const phoneModes = phone.getByRole("tablist", { name: "Modes" }).getByRole("tab");
  assert.deepEqual(await phoneModes.allInnerTexts(), ["Meetings", "People", "Calendar"]);
  assert.equal(await phone.getByRole("tab", { name: "Dictation" }).count(), 0, "A phone hides the Dictation tab");
  for (const name of ["People", "Calendar"]) { await mode(phone, name); await fits(phone); await shot(phone, `phone-${name.toLowerCase()}`); }
  // A phone has no calendar feed, so its days list the meetings recorded on them.
  const yesterday = phone.getByRole("button", { name: "Previous day" });
  for (let day = 0; day < 3 && !(await phone.getByRole("button", { name: /Product planning/ }).isVisible()); day++) await yesterday.click();
  await phone.getByRole("button", { name: /Product planning/ }).click();
  await phone.getByRole("heading", { name: "Product planning", exact: true }).waitFor();
  assert.equal(await back(), true);
  await phone.getByRole("button", { name: "Previous day" }).waitFor();
  await mode(phone, "Meetings");
  await phone.evaluate(() => window.shellTest.patch({ shown: 1 }));
  await phone.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();

  // The recording can be paused over an open drawer and in Settings.
  await phone.evaluate(() => window.shellTest.patch({ recording: { meeting: 2, recorded: 724000, paused: false, remind: false, calendarEventId: null } }));
  await phone.getByRole("button", { name: "Show Meetings" }).click();
  const phoneStrip = phone.locator(".recstrip");
  await phoneStrip.getByRole("button", { name: "Pause" }).click();
  await phoneStrip.getByRole("button", { name: "Resume" }).waitFor();
  await phone.setViewportSize({ width: 320, height: 700 });
  const stop = await phoneStrip.getByRole("button", { name: "Stop" }).boundingBox();
  assert.ok(stop.x + stop.width <= 320, "Stop fits on the smallest phone");
  await shot(phone, "phone-recording");
  await fits(phone);
  await phone.setViewportSize({ width: 390, height: 820 });
  await list.getByRole("button", { name: "Settings" }).click();
  await options.getByRole("button", { name: "Resume" }).click();
  await options.getByText(/Recording · 0:12:/).waitFor();
  await shot(phone, "phone-recording-settings");
  await options.getByRole("button", { name: "Close", exact: true }).click();
  await phone.evaluate(() => window.shellTest.patch({ recording: null }));
  if (await list.isVisible()) await back();

  // Sideways, the transcript opens beside the note and covers none of it.
  await phone.setViewportSize({ width: 820, height: 390 });
  await phone.locator(".main-col:visible").getByRole("button", { name: /Transcript/ }).click();
  await said.waitFor();
  const [left, right] = [await scroll.boundingBox(), await said.boundingBox()];
  assert.ok(right.x >= left.x + left.width - 1, "The transcript is beside the note");
  await fits(phone);
  await shot(phone, "phone-sideways");

  // A saved desktop mode of "dictation" falls back to Meetings on mobile.
  await phone.evaluate(() => localStorage.setItem("stenna.area", "dictation"));
  await phone.reload();
  await phone.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  assert.equal(await phone.getByRole("tab", { name: "Meetings" }).getAttribute("aria-selected"), "true");
  assert.equal(await phone.getByRole("tab", { name: "Dictation" }).count(), 0);
  await context.close();

  // Marked moments (#108): shown in meeting view, inline in transcript, and as
  // ticks on the playback scrubber; selecting one jumps and seeks without auto-playing.
  const momentsPage = await open({ viewport: { width: 1280, height: 800 } });
  const momentsSection = momentsPage.getByRole("region", { name: "Marked moments" });
  await momentsSection.waitFor();
  assert.equal(await momentsPage.locator(".scrub-tick").count(), 2, "Scrubber shows a tick per marked moment");
  await momentsSection.getByRole("button", { name: /Jump to marked moment at .*21:20/ }).click();
  await momentsPage.locator('.moment-mark[data-moment="102"][data-active]').waitFor();
  const seekCall = await momentsPage.evaluate(() => window.shellTest.calls.findLast((c) => c[0] === "seek"));
  assert.deepEqual(seekCall, ["seek", 1, 1280000, false], "Jumping to a moment seeks without auto-playing");
  await momentsSection.getByRole("button", { name: /Remove mark at .*21:20/ }).click();
  assert.equal(await momentsPage.locator(".scrub-tick").count(), 1, "Removing a moment updates the list and scrubber");

  // Transcript sections can also be marked as moments after the fact (e.g. imported recordings).
  const firstLine = momentsPage.locator('.line[data-segment="1"]');
  await firstLine.hover();
  const markBtn = firstLine.getByRole("button", { name: /Mark moment at / });
  await markBtn.click();
  assert.equal(await momentsPage.locator(".scrub-tick").count(), 2, "Marking a transcript line adds a moment and scrubber tick");
  await firstLine.getByRole("button", { name: /Remove moment at / }).click();
  assert.equal(await momentsPage.locator(".scrub-tick").count(), 1, "Clicking the line bookmark again removes that moment");
  await momentsPage.close();

  // A newer Stenna shows a banner. Its restart waits while Stenna records or is busy.
  const updating = await open({ viewport: { width: 1280, height: 800 } });
  const found = (status, canRestart) => updating.evaluate(([status, canRestart]) => window.shellTest.patch({
    update: { version: "0.1.0", supported: true, status, banner: true, canRestart },
  }), [status, canRestart]);
  await found({ kind: "available", version: "0.2.0" }, true);
  await updating.locator(".banner", { hasText: "Stenna 0.2.0 is available." }).getByRole("button", { name: "Update" }).click();
  assert.ok(await updating.evaluate(() => window.shellTest.calls.some((c) => c[0] === "installUpdate")), "Update asks Rust to install");
  await found({ kind: "ready", version: "0.2.0" }, false);
  assert.equal(await updating.getByRole("button", { name: "Restart now" }).isDisabled(), true, "No restart while busy");
  await shot(updating, "desk-update-ready");
  await found({ kind: "installing", version: "0.2.0" }, false);
  await updating.locator(".banner", { hasText: "Installing Stenna 0.2.0." }).waitFor();
  await found({ kind: "installFailed", version: "0.2.0", error: "Could not install it: Permission denied" }, true);
  const installs = () => updating.evaluate(() => window.shellTest.calls.filter((c) => c[0] === "installUpdate").length);
  const tries = await installs();
  await updating.getByRole("button", { name: "Try again" }).click();
  assert.equal(await installs(), tries + 1, "Try again downloads the update again");
  await updating.getByRole("button", { name: "Download page" }).click();
  assert.ok(await updating.evaluate(() => window.shellTest.calls.some((c) => c[0] === "openReleases")), "A failed install points to the releases page");
  await updating.getByRole("button", { name: "Later" }).click();
  await updating.locator(".banner", { hasText: "Stenna 0.2.0" }).waitFor({ state: "detached" });
  await updating.close();

  assert.deepEqual(errors, []);
  console.log("Shell UI passed: modes kept, notes with undo, prepared draft, panels moved and kept, settings search, compact areas, and the phone's drawers, swipes, Back, formatting and settings.");
} finally {
  await browser?.close();
  await server.close();
}
