// Runs the real React app against controlled import events, without Tauri,
// audio devices, models, or the user's data. Uses a private, ephemeral port.
// npm run test:import (requires Edge, or: npx playwright install chromium)
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = { keys: '', defaultKeys: '', error: null, capturing: false };
const meeting = (id, title) => ({ id, title, startedAt: 0, length: 60000, state: { kind: 'ready' }, tags: [] });
let overview = {
  seq: 1, revision: 1, shown: 1, meetings: [meeting(1, 'Existing meeting'), meeting(2, 'Imported meeting')],
  tags: [], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true }], cleanup: [], download: null, failed: null },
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
window.importTest = {
  calls, patch,
  task(state) { patch({ import: { name: 'Standup.m4a', state } }); }
};
export const api = {
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => ({everyone:[],similar:[],unnamed:0,unnamedMeetings:[]}),
  person: async () => [],
  overview: async () => overview,
  detail: async (id) => ({ meeting: overview.meetings.find(m => m.id === id), givenTitle: null, paused: 0, end: 60000, speakers: [], moments: [], rows: [], notes: null, myNotes: '', staleLines: 0, speechModel: null }),
  select: async (id) => { calls.push(['select', id]); patch({ shown: id }); },
  search: async () => ({ terms: [], meetings: [] }),
  chooseImport: async () => { calls.push(['chooseImport']); },
  cancelImport: async () => { calls.push(['cancelImport']); window.importTest.task({ kind: 'cancelling' }); },
  retryImport: async () => { calls.push(['retryImport']); window.importTest.task({ kind: 'transcribing', progress: 0 }); },
  dismissImport: async () => { calls.push(['dismissImport']); patch({ import: null }); }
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
  await page.getByRole("heading", { name: "Existing meeting", exact: true }).waitFor();
  const task = state => page.evaluate(state => window.importTest.task(state), state);
  const strip = page.locator(".import-strip");
  const calls = () => page.evaluate(() => window.importTest.calls);
  const waitText = text => page.waitForFunction(text =>
    document.querySelector(".import-strip")?.textContent.includes(text), text);

  await task({ kind: "transcribing", progress: 0.42 });
  await waitText("Transcribing audio \u00b7 42%");
  assert.equal(await strip.locator("progress").getAttribute("value"), "0.42");
  await page.getByRole("heading", { name: "Existing meeting", exact: true }).waitFor();
  assert.equal(await page.getByRole("button", { name: "View import" }).count(), 0);

  // Progress stays visible on a narrow screen.
  await page.setViewportSize({ width: 375, height: 700 });
  assert.equal(await strip.getByRole("button", { name: "Cancel import" }).isVisible(), true);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await task({ kind: "identifying", progress: null });
  await waitText("Waiting to identify speakers");
  assert.equal(await strip.locator("progress").getAttribute("value"), null);
  await task({ kind: "identifying", progress: 0.25 });
  await waitText("Identifying speakers \u00b7 25%");
  await strip.getByRole("button", { name: "Cancel import" }).click();
  const confirm = page.getByRole("alertdialog");
  await confirm.getByRole("button", { name: "Keep importing" }).click();
  assert.equal((await calls()).some(([name]) => name === "cancelImport"), false);
  await strip.getByRole("button", { name: "Cancel import" }).click();
  await confirm.getByRole("button", { name: "Cancel import", exact: true }).click();
  await waitText("Cancelling import");
  assert.equal(await strip.getByRole("button", { name: "Cancelling\u2026" }).isDisabled(), true);
  await task({ kind: "cancelled" });
  await waitText("Import cancelled");
  await strip.getByRole("button", { name: "Dismiss" }).click();
  await strip.waitFor({ state: "detached" });

  // Completion offers to open the meeting and never changes selection itself.
  await page.setViewportSize({ width: 1100, height: 800 });
  await task({ kind: "transcribing", progress: 0.2 });
  await waitText("Transcribing audio");
  await task({ kind: "ready", meeting: 2 });
  await waitText("Meeting ready");
  assert.equal((await calls()).some(([name]) => name === "select"), false);
  await page.getByRole("heading", { name: "Existing meeting", exact: true }).waitFor();
  await strip.getByRole("button", { name: "Open meeting" }).click();
  await page.getByRole("heading", { name: "Imported meeting", exact: true }).waitFor();
  await strip.waitFor({ state: "detached" });

  await page.getByRole("tab", { name: "Dictation", exact: true }).click();
  const selectedBefore = (await calls()).filter(([name]) => name === "select").length;
  await task({ kind: "transcribing", progress: 0.1 });
  await waitText("Transcribing audio");
  assert.equal(await page.getByRole("tab", { name: "Dictation", exact: true }).getAttribute("aria-selected"), "true");
  await task({ kind: "ready", meeting: 1 });
  await waitText("Meeting ready");
  assert.equal(await page.getByRole("tab", { name: "Dictation", exact: true }).getAttribute("aria-selected"), "true");
  assert.equal((await calls()).filter(([name]) => name === "select").length, selectedBefore);
  await strip.getByRole("button", { name: "Dismiss" }).click();

  await task({ kind: "transcribing", progress: 0.1 });
  await waitText("Transcribing audio");
  await task({ kind: "failed", error: "The audio file could not be read." });
  await strip.getByRole("alert").waitFor();
  assert.match(await strip.getByRole("alert").innerText(), /could not be read/);
  await strip.getByRole("button", { name: "Choose another file" }).click();
  assert.equal((await calls()).filter(([name]) => name === "chooseImport").length, 1);
  await strip.getByRole("button", { name: "Try again" }).click();
  await waitText("Transcribing audio");
  assert.equal((await calls()).filter(([name]) => name === "retryImport").length, 1);
  // A long filename must wrap at the app's minimum supported width.
  await page.setViewportSize({ width: 320, height: 700 });
  await page.evaluate(() => window.importTest.patch({ import: {
    name: 'A-very-long-recording-name-that-does-not-fit-in-the-sidebar-or-on-a-phone.m4a',
    state: { kind: 'transcribing', progress: 0.3 }
  } }));
  await page.emulateMedia({ colorScheme: "dark" });
  await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  if (process.env.STENNA_IMPORT_SHOT) {
    await page.screenshot({ path: process.env.STENNA_IMPORT_SHOT, animations: "disabled" });
  }
  assert.deepEqual(errors, []);
  console.log("Import UI passed: stages, narrow layout, cancellation, navigation, completion, retained failure, and retry.");
} finally {
  await browser?.close();
  await server.close();
}
