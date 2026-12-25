// Runs the real App and People area against a mocked library.
// Uses an ephemeral port, without devices, models, or the user's data.
// MONDAY_PEOPLE_SHOTS=<folder> also saves screenshots of each state.
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = { keys: '', defaultKeys: '', error: null, capturing: false };
const now = Date.now();
const daysAgo = (n, hour) => { const d = new Date(now - n * 86400000); d.setHours(hour, 0, 0, 0); return d.getTime(); };
const item = (id, title, startedAt) => ({ id, title, startedAt, length: 2400000, state: { kind: 'ready' }, tags: [] });
const meetings = [
  item(1, 'Roadmap sync', daysAgo(0, 10)), item(2, 'Customer call: Northwind', daysAgo(1, 16)),
  item(3, 'Design crit', daysAgo(1, 9)), item(4, 'Sprint review', daysAgo(3, 11)), item(5, 'Intro call', daysAgo(40, 16)),
];
let overview = {
  seq: 1, revision: 1, shown: null, meetings, tags: [], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-v3', speech: [{ id: 'parakeet-v3', name: 'Parakeet', installed: true }], cleanup: [], download: null, failed: null },
  update: { version: '0.1.0', supported: true, status: { kind: 'upToDate' }, banner: false, canRestart: true },
  problems: [], notice: null, playhead: null, writingNotes: [], notesFailure: null, dictations: [], dictating: null,
  settings: { mobile: false, shortcuts: 'external', record: shortcut, dictate: shortcut, changeMode: shortcut, pause: shortcut, mark: shortcut, pasteLast: shortcut, command: shortcut, playbackSpeed: 100,
    notes: { language: null, ollamaUrl: null, ollamaTo: 'thisDevice', autoNotes: false, template: 'default', templates: [] },
    calendar: { choice: 'off', configured: false, sourceLabel: null, file: null, hasUrl: false, urlHost: null, status: null, updatedAt: null, error: null, urlError: null, sourceSeq: 0, linksSeq: 0 },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { commandModel: null, commandRecipient: 'thisDevice', modes: [{ mode: { id: 0, name: 'Everyday', way: 'exact', language: { runsOn: 'device', model: 's1-mini', thinking: null } }, everyday: true, apps: [], to: 'thisDevice' }] } }
};
const person = (name, count, last, speakers) => ({ name, meetings: count, last, speakers });
const people = {
  everyone: [
    person('Dana Ruiz', 2, daysAgo(0, 10), [{ id: 11, name: 'Dana Ruiz' }]),
    person('Priya S.', 1, daysAgo(3, 11), [{ id: 41, name: 'Priya S.' }]),
    person('Priya Shah', 3, daysAgo(0, 10), [{ id: 12, name: 'Priya Shah' }, { id: 22, name: 'Priya Shah' }, { id: 52, name: 'priya shah' }]),
  ],
  similar: [{ from: 'Priya S.', into: 'Priya Shah' }],
  unnamed: 3,
  unnamedMeetings: [3, 4],
};
const line = (id, at, text, before = null) => ({ id, at, text, before });
const said = (name, at, text) => ({ name, at, text });
const priya = [
  { meeting: meetings[0], talk: 420000, actions: [{ text: 'Priya will send the March date to the beta group.', at: 1992000 }], lines: [
    line(101, 859000, "Recording and transcription work on the emulator. We haven't run it on a real phone yet.", said('You', 852000, "Okay, let's start with the Android beta. Where are we?")),
    line(102, 903000, "Then I'd move the beta to the first week of March and ship labels first.", said('Dana Ruiz', 894000, "For a beta, yes, if we tell people.")),
    line(103, 1660000, "Let's check the crash numbers before we decide."),
    line(104, 1700000, 'The pricing page can wait.'),
    line(105, 1800000, 'That is all from me.'),
    line(106, 1900000, 'Thanks, everyone.'),
  ] },
  { meeting: meetings[1], talk: 1260000, actions: [{ text: 'Priya to send Northwind the pricing sheet by Friday.', at: null }], lines: [
    line(201, 1082000, 'The pricing is per seat, with no limit on meetings.'),
    line(202, 2462000, "I'll send the sheet by Friday."),
  ] },
  { meeting: meetings[4], talk: 480000, actions: [], lines: [line(501, 60000, 'Nice to meet you all.')] },
];
const calls = [];
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const handler of listeners.get('overview') ?? []) handler(overview);
}
window.peopleTest = { calls };
export const api = {
  overview: async () => overview,
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => people,
  person: async (name) => name.toLowerCase() === 'priya shah' ? priya
    : name === 'Priya S.' ? [{ meeting: meetings[3], talk: 360000, actions: [], lines: [line(401, 250000, 'The export bug is fixed on Windows.')] }]
    : [{ meeting: meetings[0], talk: 60000, actions: [], lines: [line(111, 894000, 'For a beta, yes.')] }],
  renameSpeakers: async (names) => { calls.push(['renameSpeakers', names]); },
  detail: async (id) => ({ meeting: meetings.find(m => m.id === id), givenTitle: null, paused: 0, end: 2400000,
    speakers: [{ id: 12, label: 'Speaker 1', name: 'Priya Shah', givenName: 'Priya Shah', examples: [] }],
    rows: [{ kind: 'line', id: 101, at: 859000, voice: { kind: 'remote', speaker: 12 }, name: 'Priya Shah', text: 'Recording works.', dictation: false }],
    notes: null, moments: [], myNotes: '', staleLines: 0, speechModel: null }),
  search: async () => ({ terms: [], meetings: [] }),
  select: async (meeting) => { calls.push(['select', meeting]); patch({ shown: meeting }); },
  stopPlayback: async () => {},
};
export function on(name, handler) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(handler);
  return { ready: Promise.resolve(), stop: () => listeners.get(name).delete(handler) };
}
`;

const root = path.resolve(import.meta.dirname, "..");
const shots = process.env.MONDAY_PEOPLE_SHOTS;
const server = await createServer({ root, configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  const page = await browser.newPage({ viewport: { width: 1360, height: 860 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
  await page.goto(server.resolvedUrls.local[0]);
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  const shot = async (name) => { if (shots) await page.screenshot({ path: path.join(shots, `${name}.png`), animations: "disabled" }); };
  const lastCall = () => page.evaluate(() => window.peopleTest.calls.at(-1));

  // The People tab lists everyone named, and a similar name says so.
  await page.getByRole("tab", { name: "People" }).click();
  const list = page.getByRole("navigation", { name: "People" });
  await list.getByRole("button", { name: /Priya S\.\s*1 meeting · similar to Priya Shah/ }).waitFor();
  assert.match(await page.locator(".people-foot").innerText(), /3 speakers still to name, in 2 meetings\./);

  // A person: the header counts meetings labelled with the name; the newest opens with 3 lines.
  await list.getByRole("button", { name: /^Priya Shah/ }).click();
  await page.getByRole("heading", { name: "Priya Shah", level: 1 }).waitFor();
  assert.match(await page.locator(".person-head .mh-sub").innerText(), /^3 meetings labelled Priya Shah · /);
  const main = page.locator(".person-main");
  assert.equal(await main.locator(".person-meeting").first().locator(".person-line").count(), 3);
  await main.getByRole("button", { name: "Show 3 more lines" }).waitFor();
  assert.match(await main.locator(".person-meeting-head").first().innerText(), /spoke 7 min · 6 lines/);
  // Grouped by month, newest first; this month needs no year.
  const months = await main.locator(".person-month").allInnerTexts();
  assert.equal(months[0], new Date().toLocaleString(undefined, { month: "long" }));
  assert.ok(months.length >= 2);

  // Actions that mention her sit on the right, linked to their meetings.
  const actions = page.getByRole("complementary", { name: "Actions that mention Priya" });
  await actions.waitFor();
  assert.equal(await actions.locator(".person-action").count(), 2);
  assert.match(await actions.innerText(), /Roadmap sync · 0:33:12/);
  await shot("person");

  // What came before: the line before hers, named at the start of the text.
  await page.getByRole("button", { name: "Show what came before" }).click();
  assert.match(await main.locator(".person-line.before").first().innerText(), /You\s*Okay, let's start/);
  await shot("before");
  await page.getByRole("button", { name: "Hide what came before" }).click();

  // Search matches only her lines, by the start of words, and marks the match.
  const search = page.getByRole("textbox", { name: "Search what Priya said" });
  await search.fill("pric");
  await page.getByText("2 lines in 2 meetings").waitFor();
  assert.deepEqual(await main.locator("mark").allInnerTexts(), ["pric", "pric"]);
  await shot("search");
  await search.fill("pricng");
  await page.getByRole("heading", { name: "No lines match “pricng”" }).waitFor();
  await shot("noresults");
  await main.locator(".person-none").getByRole("button", { name: "Clear search" }).click();
  assert.equal(await search.inputValue(), "");

  // The similar name renames into the fuller name, and Undo puts each label back as typed.
  await main.getByRole("button", { name: "Rename to Priya Shah" }).click();
  assert.deepEqual(await lastCall(), ["renameSpeakers", [[41, "Priya Shah"]]]);
  await page.getByText("Renamed “Priya S.” to Priya Shah.").waitFor();
  await shot("renamed");
  await page.getByRole("button", { name: "Undo" }).click();
  assert.deepEqual(await lastCall(), ["renameSpeakers", [[41, "Priya S."]]]);

  // On the variant's page the box offers to rename this one, then goes to the kept person.
  await list.getByRole("button", { name: /^Priya S\./ }).click();
  await page.getByRole("heading", { name: "Priya S.", level: 1 }).waitFor();
  await main.getByRole("button", { name: "Rename this to Priya Shah" }).click();
  await page.getByRole("heading", { name: "Priya Shah", level: 1 }).waitFor();
  await page.getByText("Renamed “Priya S.” to Priya Shah.").waitFor();

  // "Not the same person" is remembered.
  await main.getByRole("button", { name: "Not the same person" }).click();
  assert.equal(await main.locator(".person-similar").count(), 0);
  assert.match(await page.evaluate(() => localStorage.getItem("monday.people.apart")), /priya s\./);

  // A narrow window hides the actions; the button opens them over the meetings, and Esc returns focus.
  await page.setViewportSize({ width: 1000, height: 800 });
  await actions.waitFor({ state: "detached" });
  const toggle = page.getByRole("button", { name: "Show actions (2)" });
  await toggle.click();
  await actions.waitFor();
  assert.equal(await page.evaluate(() => document.activeElement?.textContent), "Roadmap sync");
  await shot("narrow-open");
  await page.keyboard.press("Escape");
  await actions.waitFor({ state: "detached" });
  assert.equal(await page.evaluate(() => document.activeElement?.textContent), "Show actions (2)");
  await page.setViewportSize({ width: 1360, height: 860 });

  // A line's time opens the meeting at that line; People keeps its place.
  await main.getByRole("button", { name: "Open the meeting at 0:14:19" }).click();
  assert.deepEqual(await lastCall(), ["select", 1]);
  await page.getByRole("tab", { name: "Meetings", selected: true }).waitFor();

  // A named speaker in the meeting's Speakers panel links back to their People page.
  await page.getByRole("complementary", { name: "Transcript" }).getByRole("button", { name: /^Speakers/ }).click();
  await page.getByRole("button", { name: "Examples for Priya Shah" }).click();
  await page.getByRole("button", { name: "Meetings labelled Priya Shah (3)" }).click();
  await page.getByRole("tab", { name: "People", selected: true }).waitFor();
  await page.getByRole("heading", { name: "Priya Shah", level: 1 }).waitFor();

  // "Find speakers to name" keeps Meetings to meetings with unnamed speakers.
  await page.getByRole("button", { name: "Find speakers to name" }).click();
  await page.getByRole("button", { name: /Speakers to name/ }).waitFor();
  const titles = await page.locator(".meeting-list .meeting .t").allInnerTexts();
  assert.deepEqual(titles, ["Design crit", "Sprint review"]);
  await shot("to-name");
  await page.getByRole("button", { name: /Speakers to name/ }).click();
  assert.equal(await page.locator(".meeting-list .meeting").count(), 5);

  // Phone width: the person, with the list in a drawer and no sideways scroll.
  await page.getByRole("tab", { name: "People" }).click();
  await page.setViewportSize({ width: 380, height: 760 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await shot("phone");

  assert.deepEqual(errors, []);
  console.log("People integration passed: list, person page, months, actions, what came before, search, similar names with undo, narrow overlay, opening a meeting, the Speakers panel link, speakers to name, and phone width.");
} finally {
  await browser?.close();
  await server.close();
}
