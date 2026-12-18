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
  models: { ready: true, cleanup: { name: 'Cleanup', installed: false }, inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true }], download: null, failed: null },
  problems: [], notice: null, playhead: { meeting: 1, at: 903000, playing: true, example: null },
  writingNotes: [], notesFailure: null, dictations: [],
  settings: { mobile: false, shortcuts: 'own', record: shortcut, pause: shortcut, dictate: shortcut, pasteLast: shortcut, command: shortcut,
    chimes: true, consentReminder: false, playbackSpeed: 125, mic: 'Jabra Evolve2', output: 'Realtek Audio',
    notes: { choice: 'off', ollamaUrl: null, ollamaModel: null, autoNotes: false, recipient: null, template: 'default', templates: [] },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { pasteWith: 'ctrlV', pasteApps: [], pasteSpace: true, pasteEnter: false, overlay: true, overlayAt: 'bottom',
      cleanup: false, cleanupStyle: { styling: 'formal', structure: 'prose', context: 'general' }, commandProvider: 'off',
      recordInMeeting: false } }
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
  people: async () => ({everyone:[],similar:[],unnamed:0,unnamedMeetings:[]}),
  person: async () => [],
  openApps: async () => [],
  devices: async () => ({ inputs: ['Jabra Evolve2'], outputs: ['Realtek Audio'] }),
  overview: async () => overview,
  detail: async (id) => ({
    meeting: overview.meetings.find(m => m.id === id),
    givenTitle: null, paused: 0, end: 2468000,
    speakers: id === 1 ? speakers : [],
    rows: id === 1 ? rows : [{ kind: 'line', id: 10, at: 12000, voice: { kind: 'remote', speaker: null }, name: 'Others', text: 'Working on it.' }],
    notes: null, staleLines: 0
  }),
  changeSetting: async (change) => {
    if (change.kind !== 'recordDictationInMeeting') throw new Error('Unexpected setting: ' + change.kind);
    patch({ settings: { ...overview.settings, dictation: { ...overview.settings.dictation, recordInMeeting: change.on } } });
  },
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

  await page.getByRole("tab", { name: "Notes", exact: true }).waitFor();
  for (const tab of await page.getByRole("tab").all()) {
    assert.ok(await tab.evaluate((el) => document.getElementById(el.getAttribute("aria-controls"))?.getAttribute("aria-labelledby") === el.id));
  }
  // Both workspace tab lists support keyboard navigation.
  await page.getByRole("tab", { name: "Notes", exact: true }).press("ArrowRight");
  const speakers = page.getByRole("tabpanel", { name: /^Speakers/ });
  const speakerName = speakers.getByRole("textbox", { name: "Name of Speaker 2" });
  await speakerName.fill("Alex");
  await page.getByRole("tab", { name: /^Speakers/ }).press("ArrowLeft");
  await page.getByRole("tabpanel", { name: "Notes" }).waitFor();
  await page.getByRole("tab", { name: "Notes" }).press("ArrowRight");
  assert.equal(await speakerName.inputValue(), "Alex");
  await page.getByRole("tab", { name: "Meetings" }).press("ArrowRight");
  await page.getByRole("tabpanel", { name: "People" }).waitFor();
  await page.getByRole("tab", { name: "People" }).press("ArrowRight");
  await page.getByRole("tabpanel", { name: "Dictation" }).waitFor();
  await page.getByRole("tab", { name: "Dictation" }).press("ArrowLeft");
  await page.getByRole("tabpanel", { name: "People" }).waitFor();
  await page.getByRole("tab", { name: "People" }).press("ArrowLeft");
  await page.getByRole("tabpanel", { name: "Meetings" }).getByRole("heading", { name: "Roadmap sync" }).waitFor();

  // 1. Paper theme tokens are active by default (light mode).
  const paperBg = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--bg2").trim());
  assert.equal(paperBg, "#fdfcf9");

  // Ctrl+, opens Settings when focused, ignoring extra modifiers and leaving an open page intact.
  await page.keyboard.press("Control+Alt+,");
  assert.equal(await page.getByRole("dialog").count(), 0);
  await page.keyboard.press("Control+,");
  await page.getByRole("dialog").waitFor();
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  await page.getByRole("dialog").getByRole("heading", { name: "Appearance", exact: true }).waitFor();
  await page.keyboard.press("Control+,");
  assert.equal(await page.getByRole("dialog").getByRole("heading", { name: "Appearance", exact: true }).isVisible(), true);
  await page.keyboard.press("Escape");
  assert.equal(await page.getByRole("dialog").count(), 0);

  // 2. Open Settings › Appearance and switch to Dark (Night).
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const sections = page.getByRole("combobox", { name: "Settings section" });
  const appearance = page.getByRole("button", { name: "Appearance", exact: true });
  const darkMode = page.getByRole("button", { name: "Dark", exact: true });
  async function resizeAndCheckFocus(width, height, expected) {
    await page.setViewportSize({ width, height });
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.ok(await expected.evaluate(el => el === document.activeElement), `Focus at ${width}×${height}`);
  }
  const closeSettings = page.getByRole("button", { name: "Close", exact: true });
  for (const [width, height] of [[820, 591], [821, 590]]) {
    await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Reading" }).focus();
    await resizeAndCheckFocus(width, height, sections);
    await resizeAndCheckFocus(821, 591, appearance);
    for (const control of [darkMode, closeSettings]) {
      await control.focus();
      await resizeAndCheckFocus(width, height, control);
      await resizeAndCheckFocus(821, 591, control);
    }
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  await darkMode.click();
  const nightBg = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--bg2").trim());
  assert.equal(nightBg, "#1f1e1b");

  // Picking a built-in dark theme other than Night applies its tokens at once.
  const darkThemes = page.getByRole("radiogroup", { name: "Dark theme" });
  await darkThemes.getByRole("radio", { name: "Sage" }).check();
  const sageBg = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--bg2").trim());
  assert.equal(sageBg, "#1b211e");
  await darkThemes.getByRole("radio", { name: "Night" }).check();

  // 3. Duplicate Night into a custom theme, trigger a contrast warning, apply one-click fix, and save.
  await page.getByRole("button", { name: "Duplicate Night dark theme", exact: true }).press("Enter");
  await page.getByLabel("Name", { exact: true }).fill("Evening");
  // Set Accent to a dark colour on dark background so contrast fails.
  const hexInput = page.getByLabel("Accent hex colour");
  await hexInput.fill("#2a2a2a");
  await resizeAndCheckFocus(800, 540, hexInput);
  await resizeAndCheckFocus(1280, 800, hexInput);
  await page.locator(".chk").getByText(/needs? a look/).waitFor();
  await page.locator(".chk .ci-fix").first().click();
  await page.locator(".chk.good").getByText(/All text is readable/).waitFor();
  await page.getByRole("button", { name: "Save theme" }).click();
  assert.ok(await page.getByRole("button", { name: "Appearance", exact: true }).evaluate((el) => el === document.activeElement));
  const evening = page.getByRole("radio", { name: "Evening" });
  await evening.press("ArrowLeft");
  assert.ok(await darkThemes.getByRole("radio", { name: "High contrast" }).isChecked());
  await page.keyboard.press("ArrowRight");
  assert.ok(await evening.isChecked());
  await page.getByRole("button", { name: "Close", exact: true }).click();

  // 4. Recording and Paused states update the top bar class and status badge.
  await page.evaluate(() => window.ledgerTest.patch({
    recording: { meeting: 1, recorded: 724000, paused: false, remind: false },
  }));
  await page.locator(".shell.recording .topbar .status-badge").getByText(/Recording · 0:12:04/).waitFor();

  // Changing the setting mid-recording updates the Dictation tab without stopping the meeting.
  await page.getByRole("tab", { name: "Dictation" }).click();
  const guidance = page.getByRole("main").getByText("You can dictate while recording.", { exact: false });
  await guidance.waitFor();
  assert.match(await guidance.innerText(), /leaves dictated speech out of its meeting mic track/);
  assert.match(await guidance.innerText(), /does not mute you in your call app/);
  await page.getByRole("button", { name: "Dictation settings" }).click();
  const recordDictation = page.getByRole("switch", { name: "Record dictation in meetings" });
  assert.equal(await recordDictation.getAttribute("aria-checked"), "false");
  await recordDictation.click();
  await page.getByRole("switch", { name: "Record dictation in meetings", checked: true }).waitFor();
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await guidance.and(page.getByText(/keeps dictated speech.*labels it as dictation/)).waitFor();
  assert.match(await guidance.innerText(), /does not mute you in your call app/);
  await page.getByRole("group", { name: "Recording controls" }).getByRole("button", { name: "Pause" }).waitFor();

  await page.evaluate(() => window.ledgerTest.patch({
    recording: { meeting: 1, recorded: 724000, paused: true, remind: false },
  }));
  await page.locator(".shell.paused .topbar .status-badge.paused").getByText(/Paused · 0:12:04/).waitFor();
  await guidance.waitFor({ state: "hidden" });
  await page.evaluate(() => window.ledgerTest.patch({ recording: null }));
  await page.getByRole("tab", { name: "Meetings" }).click();

  // 5. Processing meeting shows Ledger processing box & Notes message.
  await page.getByRole("option", { name: "Weekly design crit" }).click();
  await page.getByText("Finding who said what", { exact: true }).waitFor();
  await page.getByText("62% · You can read now.", { exact: true }).waitFor();
  await page.getByText("Notes are written after speakers are found.", { exact: true }).waitFor();

  // 5b. Closing the current meeting shows the default WelcomeView with none selected.
  await page.getByRole("button", { name: "Close meeting", exact: true }).click();
  await page.getByRole("heading", { name: "Ready to record", exact: true }).waitFor();
  assert.equal(await page.getByRole("option", { selected: true }).count(), 0);
  await page.getByRole("option", { name: "Weekly design crit" }).click();
  await page.getByRole("heading", { name: "Weekly design crit", exact: true }).waitFor();

  // 6. Phone layout (360px): no horizontal overflow, and Settings navigation stays clear of Close.
  await page.getByRole("button", { name: /right panel/ }).waitFor();
  await page.setViewportSize({ width: 680, height: 740 });
  await page.getByRole("button", { name: /right panel/ }).waitFor({ state: "hidden" });
  await page.setViewportSize({ width: 360, height: 740 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await sections.waitFor();
  assert.equal(await sections.evaluate((el) => el.matches(":focus-visible")), false);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Settings", exact: true }).press("Enter");
  await sections.waitFor();
  assert.ok(await sections.evaluate((el) => el.matches(":focus-visible")));
  await sections.selectOption({ label: "Reading" });
  await page.getByRole("heading", { name: "Reading", exact: true }).waitFor();
  const picker = await sections.boundingBox();
  const close = await page.getByRole("button", { name: "Close", exact: true }).boundingBox();
  assert.ok(picker.x + picker.width <= close.x && close.x + close.width <= 360);
  const scrolled = await page.locator(".dbody").evaluate((body) => {
    body.scrollTop = body.scrollHeight;
    return body.scrollTop;
  });
  assert.ok(scrolled > 0);
  await sections.selectOption({ label: "Appearance" });
  assert.equal(await page.locator(".dbody").evaluate((body) => body.scrollTop), 0);
  await page.getByRole("button", { name: "Close", exact: true }).click();

  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("aria-label")), "Settings");

  // 7. Phone layout: closing a meeting via the actions menu shows WelcomeView with a back button to the list.
  await page.locator(".ptop").getByRole("button", { name: "Meeting actions", exact: true }).click();
  await page.getByRole("menuitem", { name: "Close meeting", exact: true }).click();
  await page.getByRole("heading", { name: "Ready to record", exact: true }).waitFor();
  await page.locator(".welcome-back").click();
  await page.getByRole("option", { name: "Roadmap sync" }).waitFor();

  assert.deepEqual(errors, []);
  console.log("Ledger UI passed: built-in themes, Appearance & Theme Editor checks/fixes, recording states, both dictation recording settings, and phone layout.");
} finally {
  await browser?.close();
  await server.close();
}
