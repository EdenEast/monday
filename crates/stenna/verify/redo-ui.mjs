// Runs the real React app against a mocked API to check transcribing a
// meeting or detecting its speakers again: all of it, a line, or a stretch of
// lines from a line's menu, to a chosen line or to the end. Also correcting a
// line by hand, and deleting from the meeting list's right-click menu: what
// the window sends, and what it shows meanwhile. No Tauri, models or user
// data.
// npm run test:redo (requires Edge, or: npx playwright install chromium)
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = { keys: '', defaultKeys: '', error: null, capturing: false };
const meeting = { id: 1, title: 'Budget review', startedAt: 0, length: 60000, state: { kind: 'ready' }, tags: [] };
const speakers = [{ id: 7, label: 'Speaker 1', name: 'Ana', givenName: 'Ana', examples: [] }, { id: 8, label: 'Speaker 2', name: 'Speaker 2', givenName: null, examples: [] }];
const line = (id, at, text, speaker) => ({ kind: 'line', id, at, text, voice: { kind: 'remote', speaker }, name: speaker === 7 ? 'Ana' : 'Speaker 2' });
const rows = [
  line(11, 0, 'Good morning everyone.', 7),
  line(12, 7000, 'Thanks, the marketing spend came in under forecast.', 8),
  line(13, 17000, 'That is good news.', 7),
  line(14, 24000, 'I will draft a proposal.', 8),
];
let overview = {
  seq: 1, revision: 1, shown: 1, meetings: [meeting],
  tags: [], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-v3', cleanup: [], download: null, failed: null, speech: [
    { id: 'parakeet-v3', name: 'Parakeet', languages: '25 European languages', installed: true },
    { id: 'cohere-v2', name: 'Cohere Transcribe 2', languages: '14 languages', installed: true },
    { id: 'whisper-base', name: 'Whisper Base', languages: '99 languages', installed: false },
  ] },
  update: { version: '0.1.0', supported: true, status: { kind: 'upToDate' }, banner: false, canRestart: true },
  problems: [], notice: null, playhead: null, writingNotes: [], notesFailure: null, dictations: [], dictating: null,
  settings: { mobile: false, shortcuts: 'external', record: shortcut, dictate: shortcut, changeMode: shortcut, pause: shortcut, mark: shortcut, pasteLast: shortcut, command: shortcut, playbackSpeed: 100,
    notes: { language: null, ollamaUrl: null, ollamaTo: 'thisDevice', autoNotes: false, template: 'default', templates: [] },
    calendar: { choice: 'off', configured: false, sourceLabel: null, file: null, hasUrl: false, urlHost: null, status: null, updatedAt: null, error: null, urlError: null, sourceSeq: 0, linksSeq: 0 },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { commandModel: null, commandRecipient: 'thisDevice', modes: [{ mode: { id: 0, name: 'Everyday', way: 'exact', language: { runsOn: 'device', model: 's1-mini', thinking: null } }, everyday: true, apps: [], to: 'thisDevice' }] } }
};
const calls = [];
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const handler of listeners.get('overview') ?? []) handler(overview);
}
window.redoTest = { calls, patch };
export const api = {
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => ({everyone:[],similar:[],unnamed:0,unnamedMeetings:[]}),
  person: async () => [],
  overview: async () => overview,
  detail: async () => ({ meeting: overview.meetings[0], givenTitle: 'Budget review', paused: 0, end: 30000, speakers, moments: [], rows, notes: null, myNotes: '', staleLines: 0, speechModel: 'parakeet-v3' }),
  select: async () => {},
  search: async () => ({ terms: [], meetings: [] }),
  redo: async (meeting, redo, lines, speech = null) => { calls.push(['redo', meeting, redo, lines, speech]); },
  seek: async (...args) => { calls.push(['seek', ...args]); },
  editSegment: async (segment, text) => { calls.push(['editSegment', segment, text]); },
  deleteMeeting: async (meeting) => { calls.push(['deleteMeeting', meeting]); },
};
export function on(name, handler) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(handler);
  return { ready: Promise.resolve(), stop: () => listeners.get(name).delete(handler) };
}
`;

const root = path.resolve(import.meta.dirname, "..");
const server = await createServer({ root, configFile: false, server: { host: "127.0.0.1", port: 0 }, logLevel: "error" });
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  const page = await browser.newPage({ viewport: { width: 1100, height: 800 } });
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/src/api.ts", route => route.fulfill({ contentType: "application/javascript", body: mockApi }));
  await page.goto(server.resolvedUrls.local[0]);
  await page.getByRole("heading", { name: "Budget review", exact: true }).waitFor();
  const calls = () => page.evaluate(() => window.redoTest.calls);
  const patch = next => page.evaluate(next => window.redoTest.patch(next), next);
  const menu = async () => {
    await page.getByRole("button", { name: "Meeting actions" }).click();
    return page.getByRole("menu");
  };
  const dialog = page.getByRole("alertdialog");

  // The whole meeting, after a confirmation that names the model that wrote it.
  await (await menu()).getByRole("menuitem", { name: "Transcribe again…" }).click();
  assert.match(await dialog.innerText(), /Current transcript · Parakeet/);
  assert.match(await dialog.innerText(), /Speaker names and My notes stay/);
  await dialog.getByRole("button", { name: "Transcribe again" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "transcript", null, "parakeet-v3"]);

  // Another voice model, for this meeting only, from the transcript panel. Only installed ones are offered.
  await page.getByRole("complementary").getByRole("button", { name: "Transcribe again…" }).click();
  await dialog.getByRole("button", { name: "Voice model: Parakeet" }).click();
  assert.equal(await dialog.getByRole("button", { name: /Whisper Base/ }).count(), 0);
  await dialog.getByRole("button", { name: /Cohere Transcribe 2/ }).click();
  await dialog.getByRole("button", { name: "Transcribe again" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "transcript", null, "cohere-v2"]);
  assert.equal(await page.evaluate(() => window.redoTest.calls.some(([name]) => name === "changeSetting")), false);

  const lineMenu = async (at) => {
    await page.getByRole("button", { name: `Actions for the line at ${at}` }).click();
    return page.getByRole("menu");
  };

  // One line, straight from its menu.
  await (await lineMenu("0:00:17")).getByRole("menuitem", { name: "Transcribe this line again" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "transcript", [13, 13], null]);

  // A stretch: from a line's menu, then the last line, in either order.
  await (await lineMenu("0:00:24")).getByRole("menuitem", { name: "Transcribe from here…" }).click();
  const bar = page.getByRole("group", { name: "Choose lines to transcribe again" });
  await bar.getByText("on its own").waitFor();
  // Choosing replaces playing and the line menus, so a click only chooses.
  assert.equal(await page.getByRole("button", { name: /^Play from/ }).count(), 0);
  assert.equal(await page.getByRole("button", { name: /^Actions for the line/ }).count(), 0);
  await page.getByRole("button", { name: "Choose the line at 0:00:07" }).click();
  await bar.getByText("3 lines").waitFor();
  assert.equal(await page.locator(".line[data-picked]").count(), 3);
  assert.equal(await page.getByRole("button", { name: "Choose the line at 0:00:00" }).getAttribute("aria-pressed"), "false");
  await bar.getByRole("button", { name: "Transcribe again" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "transcript", [12, 14], null]);
  await bar.waitFor({ state: "detached" });
  assert.equal((await calls()).some(([name]) => name === "seek"), false);

  // To the end: the last line is chosen for you, and a click moves the start.
  await (await lineMenu("0:00:17")).getByRole("menuitem", { name: "Transcribe from here…" }).click();
  await bar.getByRole("checkbox", { name: "To the end" }).check();
  await bar.getByText("2 lines").waitFor();
  assert.match(await bar.innerText(), /from 0:00:17 to the end/);
  await page.getByRole("button", { name: "Choose the line at 0:00:07" }).click();
  await bar.getByText("3 lines").waitFor();
  await bar.getByRole("button", { name: "Transcribe again" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "transcript", [12, 14], null]);

  // Detecting speakers from a line works the same way.
  await (await lineMenu("0:00:07")).getByRole("menuitem", { name: "Detect speakers from here…" }).click();
  const speakersBar = page.getByRole("group", { name: "Choose lines to detect speakers in" });
  await speakersBar.getByText("detect speakers in the line at").waitFor();
  await speakersBar.getByRole("checkbox", { name: "To the end" }).check();
  await speakersBar.getByText("Detect speakers in 3 lines").waitFor();
  if (process.env.STENNA_REDO_SHOT) {
    await page.screenshot({ path: process.env.STENNA_REDO_SHOT, animations: "disabled" });
  }
  await speakersBar.getByRole("button", { name: "Detect speakers" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "speakers", [12, 14], null]);
  await speakersBar.waitFor({ state: "detached" });

  // Cancelling sends nothing.
  let sent = (await calls()).length;
  await (await lineMenu("0:00:17")).getByRole("menuitem", { name: "Transcribe from here…" }).click();
  await bar.getByRole("button", { name: "Cancel" }).click();
  await bar.waitFor({ state: "detached" });
  assert.equal((await calls()).length, sent);
  await page.getByRole("button", { name: "Play from 0:00:17" }).waitFor();

  // Correcting a line by hand: Enter saves, Escape and blank text do not.
  await (await lineMenu("0:00:00")).getByRole("menuitem", { name: "Edit text" }).click();
  const box = page.getByRole("textbox", { name: "Text of the line at 0:00:00" });
  assert.equal(await box.inputValue(), "Good morning everyone.");
  await box.fill(" ");
  assert.equal(await page.getByRole("button", { name: "Save", exact: true }).isDisabled(), true);
  await box.fill("Good morning, everyone!");
  await box.press("Enter");
  assert.deepEqual((await calls()).at(-1), ["editSegment", 11, "Good morning, everyone!"]);
  await box.waitFor({ state: "detached" });
  sent = (await calls()).length;
  await (await lineMenu("0:00:00")).getByRole("menuitem", { name: "Edit text" }).click();
  await box.fill("Not this.");
  await box.press("Escape");
  await box.waitFor({ state: "detached" });
  assert.equal((await calls()).length, sent);

  // Detecting the whole meeting's speakers again says names can stay.
  await (await menu()).getByRole("menuitem", { name: "Detect speakers again…" }).click();
  assert.match(await dialog.innerText(), /keeps the name/);
  await dialog.getByRole("button", { name: "Detect speakers" }).click();
  assert.deepEqual((await calls()).at(-1), ["redo", 1, "speakers", null, null]);

  // While it is done again, the header says so and the actions wait.
  await patch({ redoing: [{ meeting: 1, redo: "speakers", progress: 0.2 }] });
  await page.getByText("Detecting speakers 20%").first().waitFor();
  await patch({ redoing: [{ meeting: 1, redo: "transcript", progress: 0.4 }] });
  await page.getByText("Transcribing again 40%").first().waitFor();
  assert.equal(await page.getByRole("button", { name: /^Actions for the line/ }).count(), 0);
  const busy = await menu();
  for (const name of ["Transcribe again…", "Detect speakers again…", "Delete meeting…"]) {
    assert.equal(await busy.getByRole("menuitem", { name }).getAttribute("aria-disabled"), "true", name);
  }
  await page.keyboard.press("Escape");
  await busy.waitFor({ state: "detached" });
  const listItem = page.locator(".meeting-list .meeting-area").first();
  await listItem.click({ button: "right" });
  assert.equal(await page.getByRole("menu").getByRole("menuitem", { name: "Delete meeting…" }).getAttribute("aria-disabled"), "true");
  await page.keyboard.press("Escape");
  await patch({ redoing: [] });
  await page.getByText("Transcribing again").first().waitFor({ state: "detached" });

  // Right-clicking a meeting in the list offers to delete it, after asking.
  await listItem.click({ button: "right" });
  await page.getByRole("menu").getByRole("menuitem", { name: "Delete meeting…" }).click();
  assert.match(await dialog.innerText(), /cannot be undone/);
  await dialog.getByRole("button", { name: "Delete meeting" }).click();
  assert.deepEqual((await calls()).at(-1), ["deleteMeeting", 1]);

  assert.deepEqual(errors, []);
  console.log("Redo UI passed: whole meeting, one line, a stretch, to the end, speakers from here, cancel, editing, speakers again, busy state, and deleting from the list.");
} finally {
  await browser?.close();
  await server.close();
}
