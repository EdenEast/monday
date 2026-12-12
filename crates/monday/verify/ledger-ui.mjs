// Verifies the Ledger design language: Appearance mode & themes, Theme Editor
// contrast/distinctness checks + one-click fix, Recording/Paused/Processing states,
// and responsive phone layout.
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = { keys: 'Ctrl+Alt+R', defaultKeys: 'Ctrl+Alt+R', error: null, capturing: false };
const meeting = (id, title, state = { kind: 'ready' }) => ({ id, title, startedAt: Date.now() - 600000, length: 2468000, state, tags: ['android'] });
let overview = {
  seq: 1, revision: 1, shown: 1,
  meetings: [meeting(1, 'Roadmap sync'), meeting(2, 'Weekly design crit', { kind: 'processing' })],
  tags: [{ name: 'android', count: 2 }], starting: false, recording: null,
  processing: [{ meeting: 2, progress: 0.62 }], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true }], download: null, failed: null },
  problems: [], notice: null, playhead: { meeting: 1, at: 903000, playing: true, example: null },
  writingNotes: [], notesFailure: null, dictations: [],
  settings: { mobile: false, shortcuts: 'own', record: shortcut, pause: shortcut, dictate: shortcut, pasteLast: shortcut, command: shortcut,
    playbackSpeed: 125, mic: 'Jabra Evolve2', output: 'Realtek Audio',
    notes: { choice: 'off', ollamaUrl: null, ollamaModel: null, autoNotes: false, recipient: null, template: 'default', templates: [] },
    dictation: { commandProvider: 'off' } }
};
const speakers = [
  { id: 1, label: 'Speaker 1', name: 'Priya Shah', givenName: 'Priya Shah', examples: [{ segment: 2, at: 859000, end: 865000 }] },
  { id: 2, label: 'Speaker 2', name: 'Speaker 2', givenName: null, examples: [{ segment: 3, at: 903000, end: 909000 }] }
];
const rows = [
  { kind: 'line', id: 1, at: 852000, voice: { kind: 'me' }, name: 'Me', text: "Okay, let's start with the Android beta." },
  { kind: 'line', id: 2, at: 859000, voice: { kind: 'remote', speaker: 1 }, name: 'Priya Shah', text: 'Recording and transcription work on the emulator.' },
  { kind: 'line', id: 3, at: 903000, voice: { kind: 'remote', speaker: 2 }, name: 'Speaker 2', text: 'I can lend you my mid-range phone for testing.' }
];
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const h of listeners.get('overview') ?? []) h(overview);
}
window.ledgerTest = { patch };
export const api = {
  overview: async () => overview,
  detail: async (id) => ({
    meeting: overview.meetings.find(m => m.id === id),
    givenTitle: null, paused: 0, end: 2468000,
    speakers: id === 1 ? speakers : [],
    rows: id === 1 ? rows : [{ kind: 'line', id: 10, at: 12000, voice: { kind: 'remote', speaker: null }, name: 'Others', text: 'Working on it.' }],
    notes: null, staleLines: 0
  }),
  select: async (id) => patch({ shown: id }),
  search: async () => ({ terms: [], meetings: [] }),
  startRecording: async () => {},
  pauseRecording: async () => {},
  resumeRecording: async () => {},
  stopRecording: async () => {}
};
export function on(name, handler) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(handler);
  return { ready: Promise.resolve(), stop: () => listeners.get(name).delete(handler) };
}
`;

const root = path.resolve(import.meta.dirname, "..");
const server = await createServer({ root, configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = [];
  page.on("pageerror", (err) => errors.push(err.message));
  await page.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
  await page.goto(server.resolvedUrls.local[0]);

  await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();

  // 1. Paper theme tokens are active by default (light mode).
  const paperBg = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--bg2").trim());
  assert.equal(paperBg, "#fdfcf9");

  // 2. Open Settings › Appearance and switch to Dark (Night).
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  await page.getByRole("button", { name: "Dark", exact: true }).click();
  const nightBg = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--bg2").trim());
  assert.equal(nightBg, "#1f1e1b");

  // 3. Duplicate Night into a custom theme, trigger a contrast warning, apply one-click fix, and save.
  await page.locator(".appear-group").nth(1).getByRole("button", { name: "Duplicate" }).click();
  await page.getByLabel("Name", { exact: true }).fill("Evening");
  // Set Accent to a dark colour on dark background so contrast fails.
  const hexInput = page.getByLabel("Accent hex colour");
  await hexInput.fill("#2a2a2a");
  await page.locator(".chk").getByText(/needs? a look/).waitFor();
  await page.locator(".chk .ci-fix").first().click();
  await page.locator(".chk.good").getByText(/All text is readable/).waitFor();
  await page.getByRole("button", { name: "Save theme" }).click();
  await page.locator(".tcard.on").getByText("Evening", { exact: true }).waitFor();
  await page.getByRole("button", { name: "Close", exact: true }).click();

  // 4. Recording and Paused states update the top bar class and status badge.
  await page.evaluate(() => window.ledgerTest.patch({
    recording: { meeting: 1, recorded: 724000, paused: false, remind: false },
  }));
  await page.locator(".shell.recording .topbar .status-badge").getByText(/Recording · 0:12:04/).waitFor();
  await page.evaluate(() => window.ledgerTest.patch({
    recording: { meeting: 1, recorded: 724000, paused: true, remind: false },
  }));
  await page.locator(".shell.paused .topbar .status-badge.paused").getByText(/Paused · 0:12:04/).waitFor();
  await page.evaluate(() => window.ledgerTest.patch({ recording: null }));

  // 5. Processing meeting shows Ledger processing box & Notes message.
  await page.getByRole("option", { name: "Weekly design crit" }).click();
  await page.getByText("Finding who said what", { exact: true }).waitFor();
  await page.getByText("62% · You can read now.", { exact: true }).waitFor();
  await page.getByText("Notes are written after speakers are found.", { exact: true }).waitFor();

  // 6. Phone layout (360px): no horizontal overflow, and Settings nav tabs do not overlap.
  await page.setViewportSize({ width: 360, height: 740 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.locator(".dnav button").first().waitFor();
  const navOverlap = await page.evaluate(() => {
    const rects = [...document.querySelectorAll(".dnav button")].map((el) => el.getBoundingClientRect());
    for (let i = 1; i < rects.length; i++) {
      if (rects[i].left < rects[i - 1].right - 0.5) return true;
    }
    return false;
  });
  assert.equal(navOverlap, false, "Settings nav buttons must not overlap on narrow screens");
  await page.getByRole("button", { name: "Close", exact: true }).click();

  assert.deepEqual(errors, []);
  console.log("Ledger UI passed: Paper/Night themes, Appearance & Theme Editor checks/fixes, Recording/Paused/Processing states, and phone layout.");
} finally {
  await browser?.close();
  await server.close();
}
