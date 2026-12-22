// Verifies the V13 design language: default Light/Dark/System Appearance mode,
// legacy persisted theme migration, Recording/Paused/Processing states,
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
  models: { ready: true, cleanup: [{ id: 's1-mini', name: 'S1-mini', installed: false, followsInstructions: false, usedBy: [] }], inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true, usedBy: [] }], download: null, failed: null },
  update: { version: '0.1.0', supported: true, status: { kind: 'upToDate' }, banner: false, canRestart: true },
  problems: [], notice: null, playhead: { meeting: 1, at: 903000, playing: true, example: null },
  writingNotes: [], notesFailure: null, dictations: [], dictating: null,
  settings: { mobile: false, shortcuts: 'own', record: shortcut, pause: shortcut, mark: shortcut, dictate: shortcut, pasteLast: shortcut, command: shortcut, changeMode: shortcut,
    chimes: true, consentReminder: false, checkUpdates: true, releaseWindowMemory: false, playbackSpeed: 125, mic: 'Jabra Evolve2', output: 'Realtek Audio',
    notes: { choice: 'off', ollamaUrl: null, ollamaModel: null, autoNotes: false, recipient: null, template: 'default', templates: [] },
    calendar: { choice: 'off', configured: false, sourceLabel: null, file: null, hasUrl: false, urlHost: null, status: null, updatedAt: null, error: null, urlError: null, sourceSeq: 0, linksSeq: 0 },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { pasteWith: 'ctrlV', pasteApps: [], pasteSpace: true, pasteEnter: false, overlay: true, overlayAt: 'bottom',
      modes: [{ mode: { id: 0, name: 'Everyday', way: 'exact', style: { styling: 'formal', structure: 'prose', context: 'general' }, instructions: '', voice: null, language: { runsOn: 'device', model: 's1-mini', thinking: null } }, everyday: true, apps: [], to: 'thisDevice' }], keepPicked: false, commandModel: null, commandRecipient: 'thisDevice',
      recordInMeeting: false } }
};
const speakers = [
  { id: 1, label: 'Speaker 1', name: 'Priya Shah', givenName: 'Priya Shah', examples: [{ segment: 2, at: 859000, end: 865000 }] },
  { id: 2, label: 'Speaker 2', name: 'Speaker 2', givenName: null, examples: [{ segment: 3, at: 903000, end: 909000 }] }
];
const rows = [
  { kind: 'line', id: 1, at: 852000, voice: { kind: 'me' }, name: 'Me', text: "Okay, let's start with the Android beta." },
  { kind: 'line', id: 2, at: 859000, voice: { kind: 'remote', speaker: 1 }, name: 'Priya Shah', text: 'Recording and transcription work on the emulator.' },
  { kind: 'line', id: 3, at: 903000, voice: { kind: 'remote', speaker: 2 }, name: 'Speaker 2', text: 'I can lend you my mid-range phone for testing.' },
  { kind: 'line', id: 4, at: 915000, voice: { kind: 'remote', speaker: null }, name: 'Others', text: 'Sounds good.' }
];
const notes = {
  author: 'Ollama', template: 'default', edited: false,
  sections: [
    { kind: 'decisions', heading: 'Decisions', items: [
      { text: 'Run the Android beta on real phones.', sources: [1, 2, 4] }
    ] }
  ]
};
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const h of listeners.get('overview') ?? []) h(overview);
}
window.ledgerTest = { patch };
export const api = {
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => ({everyone:[],similar:[],unnamed:0,unnamedMeetings:[]}),
  person: async () => [],
  openApps: async () => [],
  harnesses: async () => [],
  devices: async () => ({ inputs: ['Jabra Evolve2'], outputs: ['Realtek Audio'] }),
  overview: async () => overview,
  detail: async (id) => ({
    meeting: overview.meetings.find(m => m.id === id),
    givenTitle: null, paused: 0, end: 2468000,
    speakers: id === 1 ? speakers : [],
    rows: id === 1 ? rows : [{ kind: 'line', id: 10, at: 12000, voice: { kind: 'remote', speaker: null }, name: 'Others', text: 'Working on it.' }],
    notes: id === 1 ? notes : null, moments: [], myNotes: '', staleLines: 0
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

  for (const tab of await page.getByRole("tab").all()) {
    assert.ok(await tab.evaluate((el) => document.getElementById(el.getAttribute("aria-controls"))?.getAttribute("aria-labelledby") === el.id));
  }
  // A half-typed speaker name survives switching panels.
  const transcript = page.getByRole("complementary", { name: "Transcript" });
  const speakers = page.getByRole("complementary", { name: "Speakers" });
  await transcript.getByRole("button", { name: /^Speakers/ }).click();
  const speakerName = speakers.getByRole("textbox", { name: "Name of Speaker 2" });
  await speakerName.fill("Alex");
  await speakers.getByRole("button", { name: /^Transcript/ }).click();
  await transcript.waitFor();
  await transcript.getByRole("button", { name: /^Speakers/ }).click();
  assert.equal(await speakerName.inputValue(), "Alex");
  // The modes support keyboard navigation.
  for (const [from, key, to] of [["Meetings", "ArrowDown", "Dictation"], ["Dictation", "ArrowDown", "People"], ["People", "ArrowUp", "Dictation"], ["Dictation", "ArrowUp", "Meetings"]]) {
    await page.getByRole("tab", { name: from }).press(key);
    await page.getByRole("tabpanel", { name: to }).waitFor();
  }
  await page.getByRole("tabpanel", { name: "Meetings" }).getByRole("heading", { name: "Roadmap sync" }).waitFor();

  // 1. Authoritative V13 Light tokens are active by default (light mode).
  const lightTokens = await page.evaluate(() => {
    const s = getComputedStyle(document.body);
    return { bg2: s.getPropertyValue("--bg2").trim(), side: s.getPropertyValue("--side").trim(), ac: s.getPropertyValue("--ac").trim() };
  });
  assert.deepEqual(lightTokens, { bg2: "#ffffff", side: "#f6f6f6", ac: "#6842c7" });

  // 1b. Legacy v2 persisted custom/built-in themes migrate cleanly to authoritative V13 schemes,
  // preserving mode without crashing or leaving old themes active.
  await page.evaluate(() => {
    localStorage.clear();
    localStorage.setItem("monday.appearance.v2", JSON.stringify({
      mode: "dark",
      lightTheme: "sage-light",
      darkTheme: "custom-evening",
      customThemes: [{ id: "custom-evening", name: "Evening", base: "dark", tokens: { bg2: "#123456" } }],
    }));
  });
  await page.reload();
  await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  const migratedDark = await page.evaluate(() => ({
    theme: document.documentElement.dataset.theme,
    bg2: getComputedStyle(document.body).getPropertyValue("--bg2").trim(),
    ac: getComputedStyle(document.body).getPropertyValue("--ac").trim(),
    v3: JSON.parse(localStorage.getItem("monday.appearance.v3") ?? "null"),
    v2: localStorage.getItem("monday.appearance.v2"),
  }));
  assert.deepEqual(migratedDark, {
    theme: "dark",
    bg2: "#1e1e1e",
    ac: "#b6a0ff",
    v3: { mode: "dark", theme: "Default", added: [], accent: null, snippets: [], colourSpeakerNames: true },
    v2: null,
  });

  // Existing v3 prefs without `colourSpeakerNames` migrate safely with speaker-name colouring enabled.
  await page.evaluate(() => {
    localStorage.clear();
    localStorage.setItem("monday.appearance.v3", JSON.stringify({ mode: "dark" }));
  });
  await page.reload();
  await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.colourSpeakerNames), "true");
  assert.deepEqual(
    await page.evaluate(() => JSON.parse(localStorage.getItem("monday.appearance.v3") ?? "null")),
    { mode: "dark", theme: "Default", added: [], accent: null, snippets: [], colourSpeakerNames: true },
  );

  // Corrupt legacy storage falls back safely to Match system (light under default headless media).
  await page.evaluate(() => {
    localStorage.clear();
    localStorage.setItem("monday.appearance.v1", "{not valid json");
  });
  await page.reload();
  await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "light");
  assert.equal(await page.evaluate(() => document.documentElement.dataset.colourSpeakerNames), "true");
  assert.deepEqual(
    await page.evaluate(() => JSON.parse(localStorage.getItem("monday.appearance.v3") ?? "null")),
    { mode: "system", theme: "Default", added: [], accent: null, snippets: [], colourSpeakerNames: true },
  );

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

  // 2. Open Settings › Appearance and switch to Dark.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const appearance = page.getByRole("button", { name: "Appearance", exact: true });
  const darkMode = page.getByRole("button", { name: "Dark", exact: true });
  async function resizeAndCheckFocus(width, height, expected) {
    await page.setViewportSize({ width, height });
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.ok(await expected.evaluate(el => el === document.activeElement), `Focus at ${width}×${height}`);
  }
  const closeSettings = page.getByRole("button", { name: "Close", exact: true });
  // Turning into a phone takes the list of sections away, and its Back button takes over the focus.
  const toList = page.getByRole("button", { name: "Back to all settings" });
  for (const [width, height] of [[640, 800], [900, 500]]) {
    await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Reading" }).focus();
    await resizeAndCheckFocus(width, height, toList);
    await resizeAndCheckFocus(1280, 800, appearance);
    for (const control of [darkMode, closeSettings]) {
      await control.focus();
      await resizeAndCheckFocus(width, height, control);
      await resizeAndCheckFocus(1280, 800, control);
    }
  }
  await page.setViewportSize({ width: 1280, height: 800 });
  await darkMode.click();
  const darkTokens = await page.evaluate(() => {
    const s = getComputedStyle(document.body);
    return { bg2: s.getPropertyValue("--bg2").trim(), side: s.getPropertyValue("--side").trim(), ac: s.getPropertyValue("--ac").trim() };
  });
  assert.deepEqual(darkTokens, { bg2: "#1e1e1e", side: "#262626", ac: "#b6a0ff" });

  const themeGroup = page.getByRole("group", { name: "Light or dark" });
  assert.deepEqual(await themeGroup.getByRole("button").allInnerTexts(), ["Match system", "Dark", "Light"]);
  await themeGroup.getByRole("button", { name: "Light", exact: true }).click();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "light");
  await darkMode.click();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "dark");
  await themeGroup.getByRole("button", { name: "Light", exact: true }).click();
  await page.getByRole("button", { name: "Close", exact: true }).click();

  // 2b. Colour speaker names: default ON colours speaker names only (transcript, note citations, Speakers panel),
  // keeps unknown speakers/timestamps/body/borders neutral, persists toggle across reloads and theme switches in Light & Dark.
  async function readSurfaceColours() {
    await transcript.waitFor();
    const txAndNotes = await page.evaluate(() => {
      const color = (sel) => {
        const el = document.querySelector(sel);
        if (!el) throw new Error(`Missing element: ${sel}`);
        return getComputedStyle(el).color;
      };
      const line2 = document.querySelector('.line[data-segment="2"]');
      const cites = [...document.querySelectorAll(".note-source")];
      const citeByPrefix = (prefix) => {
        const btn = cites.find((el) => el.querySelector(".note-source-name")?.textContent?.trim() === prefix);
        if (!btn) throw new Error(`Missing citation ${prefix}`);
        return {
          name: getComputedStyle(btn.querySelector(".note-source-name")).color,
          time: getComputedStyle(btn.querySelector(".note-source-time")).color,
        };
      };
      return {
        attr: document.documentElement.dataset.colourSpeakerNames,
        theme: document.documentElement.dataset.theme,
        youName: color('.line[data-segment="1"] .line-nm'),
        priyaName: color('.line[data-segment="2"] .line-nm'),
        priyaTime: color('.line[data-segment="2"] .line-tm'),
        priyaText: color('.line[data-segment="2"] .line-txt'),
        priyaBorderLeftWidth: getComputedStyle(line2).borderLeftWidth,
        speaker2Name: color('.line[data-segment="3"] .line-nm'),
        othersName: color('.line[data-segment="4"] .line-nm'),
        citeYou: citeByPrefix("@You"),
        citePriya: citeByPrefix("@Priya"),
        citeOthers: citeByPrefix("@Others"),
      };
    });
    await transcript.getByRole("button", { name: /^Speakers/ }).click();
    await speakers.waitFor();
    const panelNames = await page.evaluate(() => {
      const names = [...document.querySelectorAll(".spks .whd strong, .spks .skh strong")];
      return Object.fromEntries(names.map((el) => [el.textContent.trim(), getComputedStyle(el).color]));
    });
    await speakers.getByRole("button", { name: /^Transcript/ }).click();
    await transcript.waitFor();
    return { ...txAndNotes, panelNames };
  }

  // Light scheme, enabled by default.
  const lightOn = await readSurfaceColours();
  assert.equal(lightOn.attr, "true");
  assert.equal(lightOn.youName, "rgb(79, 94, 0)"); // --sp0
  assert.equal(lightOn.priyaName, "rgb(138, 75, 18)"); // --sp1
  assert.equal(lightOn.speaker2Name, "rgb(31, 85, 117)"); // --sp2
  assert.equal(lightOn.othersName, "rgb(102, 102, 102)"); // neutral --t2, never --unk
  assert.equal(lightOn.priyaTime, "rgb(102, 102, 102)"); // timestamp stays --t2
  assert.equal(lightOn.priyaText, "rgb(40, 40, 40)"); // body text stays --t
  assert.equal(lightOn.priyaBorderLeftWidth, "0px"); // no coloured border added
  assert.deepEqual(lightOn.citeYou, { name: "rgb(79, 94, 0)", time: "rgb(102, 102, 102)" });
  assert.deepEqual(lightOn.citePriya, { name: "rgb(138, 75, 18)", time: "rgb(102, 102, 102)" });
  assert.deepEqual(lightOn.citeOthers, { name: "rgb(104, 66, 199)", time: "rgb(102, 102, 102)" }); // unknown stays default link style
  assert.equal(lightOn.panelNames["Priya Shah"], lightOn.priyaName);
  assert.equal(lightOn.panelNames["Speaker 2"], lightOn.speaker2Name);

  // Toggle OFF via associated label in Settings › Appearance; verify neutral style in Light,
  // mode switches and quick ribbon theme toggle preserve OFF, and reload keeps OFF.
  const readingFontBefore = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--read-font").trim());
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  const speakerToggle = page.getByRole("switch", { name: "Colour speaker names" });
  assert.equal(await speakerToggle.getAttribute("aria-checked"), "true");
  await page.getByText("Colour speaker names", { exact: true }).click();
  assert.equal(await speakerToggle.getAttribute("aria-checked"), "false");
  await page.getByRole("button", { name: "Close", exact: true }).click();

  const lightOff = await readSurfaceColours();
  assert.equal(lightOff.attr, "false");
  assert.equal(lightOff.youName, "rgb(40, 40, 40)"); // neutral --t
  assert.equal(lightOff.priyaName, "rgb(40, 40, 40)");
  assert.equal(lightOff.speaker2Name, "rgb(40, 40, 40)");
  assert.equal(lightOff.othersName, "rgb(102, 102, 102)");
  assert.deepEqual(lightOff.citePriya, { name: "rgb(104, 66, 199)", time: "rgb(102, 102, 102)" });
  assert.equal(lightOff.panelNames["Priya Shah"], "rgb(40, 40, 40)");
  assert.equal(lightOff.panelNames["Speaker 2"], "rgb(40, 40, 40)");

  // Quick theme switch in ribbon (Light -> Dark -> Light -> Dark) preserves colourSpeakerNames=false.
  await page.getByRole("button", { name: "Use dark theme" }).click();
  assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "dark");
  assert.equal(await page.evaluate(() => document.documentElement.dataset.colourSpeakerNames), "false");
  await page.getByRole("button", { name: "Use light theme" }).click();
  await page.getByRole("button", { name: "Use dark theme" }).click();
  assert.deepEqual(
    await page.evaluate(() => JSON.parse(localStorage.getItem("monday.appearance.v3") ?? "null")),
    { mode: "dark", theme: "Default", added: [], accent: null, snippets: [], colourSpeakerNames: false },
  );

  // Reload preserves Dark + colourSpeakerNames=false (neutral in Dark).
  await page.reload();
  await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  const darkOff = await readSurfaceColours();
  assert.equal(darkOff.theme, "dark");
  assert.equal(darkOff.attr, "false");
  assert.equal(darkOff.priyaName, "rgb(224, 224, 224)"); // Dark neutral --t
  assert.deepEqual(darkOff.citePriya, { name: "rgb(182, 160, 255)", time: "rgb(170, 170, 170)" });
  assert.equal(darkOff.panelNames["Priya Shah"], "rgb(224, 224, 224)");

  // Toggle back ON in Dark scheme; verify Dark speaker palette across all surfaces + mode change preservation.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Appearance", exact: true }).click();
  assert.equal(await speakerToggle.getAttribute("aria-checked"), "false");
  await speakerToggle.click();
  assert.equal(await speakerToggle.getAttribute("aria-checked"), "true");
  await page.getByRole("group", { name: "Light or dark" }).getByRole("button", { name: "Light", exact: true }).click();
  assert.equal(await speakerToggle.getAttribute("aria-checked"), "true");
  await page.getByRole("group", { name: "Light or dark" }).getByRole("button", { name: "Dark", exact: true }).click();
  assert.equal(await speakerToggle.getAttribute("aria-checked"), "true");
  await page.getByRole("button", { name: "Close", exact: true }).click();

  const darkOn = await readSurfaceColours();
  assert.equal(darkOn.theme, "dark");
  assert.equal(darkOn.attr, "true");
  assert.equal(darkOn.youName, "rgb(197, 220, 108)"); // Dark --sp0
  assert.equal(darkOn.priyaName, "rgb(229, 180, 124)"); // Dark --sp1
  assert.equal(darkOn.speaker2Name, "rgb(143, 196, 240)"); // Dark --sp2
  assert.equal(darkOn.othersName, "rgb(170, 170, 170)"); // Dark neutral --t2
  assert.equal(darkOn.priyaTime, "rgb(170, 170, 170)");
  assert.equal(darkOn.priyaText, "rgb(224, 224, 224)");
  assert.equal(darkOn.priyaBorderLeftWidth, "0px");
  assert.deepEqual(darkOn.citeYou, { name: "rgb(197, 220, 108)", time: "rgb(170, 170, 170)" });
  assert.deepEqual(darkOn.citePriya, { name: "rgb(229, 180, 124)", time: "rgb(170, 170, 170)" });
  assert.deepEqual(darkOn.citeOthers, { name: "rgb(182, 160, 255)", time: "rgb(170, 170, 170)" });
  assert.equal(darkOn.panelNames["Priya Shah"], darkOn.priyaName);
  assert.equal(darkOn.panelNames["Speaker 2"], darkOn.speaker2Name);
  assert.equal(
    await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--read-font").trim()),
    readingFontBefore,
  );

  // 4. Recording and Paused states update the recording strip.
  await page.evaluate(() => window.ledgerTest.patch({
    recording: { meeting: 1, recorded: 724000, paused: false, remind: false },
  }));
  await page.locator(".recstrip .status-badge").getByText(/Recording · 0:12:04/).waitFor();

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
  await page.locator(".recstrip[data-paused] .status-badge.paused").getByText(/Paused · 0:12:04/).waitFor();
  await page.evaluate(() => window.ledgerTest.patch({ recording: null }));
  await page.getByRole("tab", { name: "Meetings" }).click();

  // 5. Processing meeting shows the processing box & Notes message.
  await page.getByRole("option", { name: "Weekly design crit" }).click();
  await page.getByText("Finding who said what", { exact: true }).waitFor();
  await page.getByText("62% · You can read now.", { exact: true }).waitFor();
  await page.getByText("Notes are written after speakers are found.", { exact: true }).waitFor();

  // 5b. Closing the current meeting shows the next meeting, with none selected.
  await page.getByRole("button", { name: "Close meeting", exact: true }).click();
  await page.getByRole("heading", { name: "New meeting", exact: true }).waitFor();
  assert.equal(await page.getByRole("option", { selected: true }).count(), 0);
  await page.getByRole("option", { name: "Weekly design crit" }).click();
  await page.getByRole("heading", { name: "Weekly design crit", exact: true }).waitFor();

  // 6. Phone layout (360px): no horizontal overflow, and Settings show the sections, then one of them.
  await page.setViewportSize({ width: 360, height: 740 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  const showMeetings = page.getByRole("button", { name: "Show Meetings" });
  const openSettings = page.getByRole("complementary", { name: "Meetings" }).getByRole("button", { name: "Settings", exact: true });
  await showMeetings.click();
  await openSettings.press("Enter");
  const reading = page.getByRole("button", { name: "Reading", exact: true });
  await reading.click();
  await page.getByRole("heading", { name: "Reading", exact: true }).waitFor();
  assert.equal(await reading.isVisible(), false);
  const scrolled = await page.locator(".dbody").evaluate((body) => {
    body.scrollTop = body.scrollHeight;
    return body.scrollTop;
  });
  assert.ok(scrolled > 0);
  await toList.click();
  assert.ok(await reading.evaluate((el) => el === document.activeElement));
  await appearance.click();
  assert.equal(await page.locator(".dbody").evaluate((body) => body.scrollTop), 0);
  await closeSettings.click();
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("aria-label")), "Settings");

  // 7. Phone layout: closing a meeting shows the next one, with the list a button away.
  await page.getByRole("button", { name: "Close Meetings" }).click();
  await page.getByRole("button", { name: "Close meeting", exact: true }).click();
  await page.getByRole("heading", { name: "New meeting", exact: true }).waitFor();
  await showMeetings.click();
  await page.getByRole("option", { name: "Roadmap sync" }).waitFor();

  assert.deepEqual(errors, []);
  console.log("Design language UI passed: V13 light/dark/system themes, legacy preference migration, recording states, both dictation recording settings, and phone layout.");
} finally {
  await browser?.close();
  await server.close();
}
