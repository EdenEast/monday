// Runs the real App and the real overlay page against mocked Rust to check
// dictation modes: adding, editing and deleting one, moving an app, picking a
// language model, a provider that is not signed in, writing again, the
// settings they share, and the overlay's list of modes.
// Uses an ephemeral port, without devices, models, or the user's data.
// MONDAY_MODES_SHOTS=<folder> also saves screenshots of each state.
import assert from "node:assert/strict";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

const mockApi = `
const listeners = new Map();
const shortcut = (keys) => ({ keys, defaultKeys: keys, error: null, capturing: false });
const now = Date.now();
const prose = { styling: 'semi-formal', structure: 'lists', context: 'general' };
const s1 = { runsOn: 'device', model: 's1-mini', thinking: null };
const mode = (id, name, more = {}) => ({ id, name, way: 'tidy', style: prose, instructions: '', voice: null, language: s1, ...more });
const company = { claude: 'anthropic', codex: 'openAi', gemini: 'google' };
const info = (mode, apps = []) => ({ mode, everyday: mode.id === 0, apps, to: mode.way === 'exact' ? 'thisDevice' : company[mode.language.runsOn] ?? 'thisDevice' });
const speech = (id, name, installed) => ({ id, name, installed, languages: '25 European languages', about: 'Fast.', credit: '', size: 670000000, usedBy: [] });
const cleanup = (id, name, installed, followsInstructions) => ({ id, name, installed, followsInstructions, languages: 'English', about: 'Tidies.', credit: '', size: 484000000, usedBy: [] });
const calls = [];
let overview = {
  seq: 1, revision: 1, shown: null, meetings: [], tags: [], starting: false, recording: null, processing: [], redoing: [], import: null,
  models: { ready: true, inUse: 'parakeet-ultra', sharedSize: 0, queued: [], download: null, failed: null,
    speech: [speech('parakeet-ultra', 'Parakeet Ultra', true), speech('cohere-v2', 'Cohere Transcribe 2', true), speech('whisper-small', 'Whisper Small', false)],
    cleanup: [cleanup('s1-mini', 'S1-mini', true, false), cleanup('cleanup1', 'Spokenly Cleanup 1', true, false), cleanup('qwen2b', 'Qwen 3.5 2B', false, true)] },
  update: { version: '0.1.0', supported: true, status: { kind: 'upToDate' }, banner: false, canRestart: true },
  problems: [], notice: null, playhead: null, writingNotes: [], notesFailure: null, dictating: null,
  dictations: [
    { id: 2, at: now - 60000, text: 'can you send the budget', heard: 'um can you send the budget', mode: 1, app: 'Slack.exe', unwritten: null, pasted: 'sent', again: null },
    { id: 1, at: now - 600000, text: 'um hello sam', heard: 'um hello sam', mode: 0, app: 'notepad.exe', unwritten: 'Claude took too long', pasted: 'sent', again: null },
  ],
  settings: { mobile: false, shortcuts: 'own', canConfigureShortcuts: false, shortcutsError: null,
    record: shortcut('Ctrl+Alt+R'), pause: shortcut('Ctrl+Alt+P'), mark: shortcut('Ctrl+Alt+M'), dictate: shortcut('Ctrl+Alt+D'), pasteLast: shortcut('Ctrl+Alt+V'),
    command: shortcut('Ctrl+Alt+C'), changeMode: shortcut('Ctrl+Alt+S'), cancel: shortcut('Escape'),
    chimes: true, consentReminder: true, checkUpdates: true, releaseWindowMemory: false, playbackSpeed: 100, mic: null, output: null, exportFolder: null, setupCompleted: true,
    notes: { language: null, ollamaUrl: 'http://localhost:11434', ollamaTo: 'thisDevice', autoNotes: false, template: 'default', templates: [] },
    calendar: { choice: 'off', configured: false, sourceLabel: null, file: null, hasUrl: false, urlHost: null, status: null, updatedAt: null, error: null, urlError: null, sourceSeq: 0, linksSeq: 0 },
    obsidian: { on: false, vault: '', folder: '', name: '', template: null, createOnRecord: false, includeTranscript: false, error: null },
    dictation: { pasteWith: 'ctrlV', pasteApps: [], pasteSpace: true, pasteEnter: false, overlay: true, overlayAt: 'bottom', unloadSpeechModel: null,
      modes: [info(mode(0, 'Everyday')), info(mode(1, 'Chat', { style: { styling: 'casual', structure: 'prose', context: 'general' } }), ['Slack.exe'])],
      keepPicked: false, commandModel: null, commandRecipient: 'thisDevice', recordInMeeting: false } }
};
function patch(next) {
  overview = { ...overview, ...next, seq: overview.seq + 1 };
  for (const handler of listeners.get('overview') ?? []) handler(overview);
}
const dictation = (next) => patch({ settings: { ...overview.settings, dictation: { ...overview.settings.dictation, ...next } } });
let gemini = 'signedOut';
const harness = (id, name, company, program, kind, models, hasThinking) => ({ id, name, company, program, readiness: { kind }, models: kind === 'ready' ? models : [],
  suggested: { runsOn: id, model: models[0].id, thinking: hasThinking ? 'low' : null }, hasThinking, keepsCopy: id === 'gemini' });
window.modesTest = { calls, patch, overview: () => overview, everyday: (more) => dictation({ modes: overview.settings.dictation.modes.map((i) => i.everyday ? info({ ...i.mode, ...more }) : i) }), signedIn: () => { gemini = 'ready'; } };
export const api = new Proxy({
  overview: async () => overview,
  userCss: async () => ({ themes: [], snippets: [] }),
  people: async () => ({ everyone: [], similar: [], unnamed: 0, unnamedMeetings: [] }),
  calendarEvents: async () => ({ events: [], updatedAt: null, error: null, eventMeetings: {}, eventNotes: {} }),
  openApps: async () => ['Slack.exe', 'OUTLOOK.EXE', 'notepad.exe'],
  ollamaModels: async () => ['gemma', 'qwen'],
  devices: async () => ({ inputs: [], outputs: [] }),
  harnesses: async () => [
    harness('claude', 'Claude', 'Anthropic', 'claude', 'ready', [{ id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5' }, { id: 'claude-opus-5-5', name: 'Claude Opus 5.5' }], true),
    harness('codex', 'Codex', 'OpenAI', 'codex', 'notInstalled', [{ id: 'gpt-6-luna', name: 'GPT-6 Luna' }], true),
    harness('gemini', 'Gemini', 'Google', 'agy', gemini, [{ id: 'gemini-helium-low', name: 'Gemini Helium (Low)' }], false),
  ],
  changeSetting: async (change) => {
    calls.push(['changeSetting', change]);
    const { modes } = overview.settings.dictation;
    if (change.kind === 'saveMode') {
      const old = modes.find(({ mode }) => mode.id === change.mode.id);
      const saved = { ...change.mode, name: change.mode.name.trim() || old.mode.name };
      dictation({ modes: old ? modes.map((i) => i === old ? info(saved, i.apps) : i) : [...modes, info(saved)] });
    }
    if (change.kind === 'deleteMode') dictation({ modes: modes.filter(({ mode }) => mode.id !== change.id) });
    if (change.kind === 'giveApp' || change.kind === 'takeApp') {
      const key = (app) => app.toLowerCase().replace(/\\.exe$/, '');
      dictation({ modes: modes.map((i) => ({ ...i, apps: [...i.apps.filter((app) => key(app) !== key(change.app)), ...(i.mode.id === change.mode ? [change.app] : [])] })) });
    }
    if (change.kind === 'keepPickedMode') dictation({ keepPicked: change.on });
  },

  writeAgain: async (id, mode) => {
    calls.push(['writeAgain', id, mode]);
    patch({ dictations: overview.dictations.map((d) => d.id === id ? { ...d, again: { kind: 'writing', mode } } : d) });
  },
}, { get: (known, name) => known[name] ?? (async (...args) => { calls.push([name, ...args]); return []; }) });
export function on(name, handler) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(handler);
  return { ready: Promise.resolve(), stop: () => listeners.get(name).delete(handler) };
}
`;

const root = path.resolve(import.meta.dirname, "..");
const s1 = { runsOn: "device", model: "s1-mini", thinking: null };
const shots = process.env.MONDAY_MODES_SHOTS;
const server = await createServer({ root, configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
const errors = [];
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  const newPage = async (options) => {
    const page = await browser.newPage(options);
    page.setDefaultTimeout(5000);
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => { if (message.type() === "error") errors.push(message.text()); });
    return page;
  };
  // Puts a page on a Mac, which it reads as it loads.
  const onMac = (page) => page.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const open = async (options, mac = false) => {
    const page = await newPage(options);
    if (mac) await onMac(page);
    await page.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
    await page.goto(server.resolvedUrls.local[0]);
    await page.getByRole("tab", { name: "Dictation", exact: true }).click();
    await page.getByRole("heading", { name: "Modes", exact: true }).waitFor();
    return page;
  };
  const shot = async (page, name, options = {}) => {
    if (shots) await page.screenshot({ path: path.join(shots, `${name}.png`), animations: "disabled", ...options });
  };
  const fits = async (page) => assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "No sideways scroll");
  const calls = (page, name) => page.evaluate((name) => window.modesTest.calls.filter(([call]) => call === name).map(([, ...rest]) => rest), name);
  const lastChange = async (page) => (await calls(page, "changeSetting")).at(-1)[0];
  const focused = (locator) => locator.evaluate((el) => el === document.activeElement);

  /* ---------- the list ---------- */
  const page = await open({ viewport: { width: 1280, height: 1000 } });
  const main = page.getByRole("main");
  const row = (name) => main.locator(".mode-list > li > button").filter({ has: page.getByText(name, { exact: true }) });
  assert.match(await row("Everyday").innerText(), /Tidied · semi-formal · lists\s+Parakeet Ultra \+ S1-mini\s+Everywhere else/);
  assert.match(await row("Chat").innerText(), /Tidied · casual\s+Parakeet Ultra \+ S1-mini\s+Slack$/);
  assert.equal((await calls(page, "harnesses")).length, 0);
  assert.equal(await main.getByText("send the text away").count(), 0);
  await shot(page, "list");

  /* ---------- a new mode, and an app that moves to it ---------- */
  await main.getByRole("button", { name: "Add a mode" }).click();
  await shot(page, "new");
  await main.getByRole("button", { name: /^Email/ }).click();
  const name = main.getByRole("textbox", { name: "Mode name" });
  assert.equal(await name.inputValue(), "Email");
  assert.deepEqual(await lastChange(page), { kind: "saveMode", mode: {
    id: 2, name: "Email", way: "tidy", style: { styling: "semi-formal", structure: "lists", context: "email" }, instructions: "", voice: null,
    language: { runsOn: "device", model: "s1-mini", thinking: null },
  } });
  assert.ok(await focused(main.getByRole("button", { name: "Dictation", exact: true })), "Focus follows to the new screen");
  await main.getByText("With no apps, you pick this mode").waitFor();
  const app = main.getByRole("combobox", { name: "Application name" });
  await app.fill("slack");
  await main.getByText("Slack uses Chat now. Adding it moves it here.").waitFor();
  await page.keyboard.press("Escape");
  await main.getByRole("button", { name: "Add", exact: true }).click();
  await main.getByText("Slack moved here from Chat.").waitFor();
  assert.deepEqual(await lastChange(page), { kind: "giveApp", app: "slack", mode: 2 });
  await main.getByRole("list", { name: "Apps that use this mode" }).getByText("Slack").waitFor();

  /* ---------- style ---------- */
  await main.getByRole("button", { name: "Formal", exact: true }).click();
  assert.equal((await lastChange(page)).mode.style.styling, "formal");
  await main.getByRole("switch", { name: "Make lists" }).click();
  assert.equal((await lastChange(page)).mode.style.structure, "prose");
  await shot(page, "editor", { fullPage: true });

  /* ---------- models ---------- */
  // The same two buttons as New meeting. A mode may follow the meetings' voice model.
  await main.getByRole("button", { name: "Voice model: Same as meetings · Parakeet Ultra" }).click();
  const voices = main.getByRole("list", { name: "Voice models" }).getByRole("button");
  assert.deepEqual((await voices.allInnerTexts()).map((text) => text.split("\n")[0]),
    ["Same as meetings · Parakeet Ultra", "Parakeet Ultra", "Cohere Transcribe 2", "Manage voice models"]);
  await voices.filter({ hasText: "Cohere Transcribe 2" }).click();
  assert.equal((await lastChange(page)).mode.voice, "cohere-v2");
  await main.getByRole("button", { name: "Voice model: Cohere Transcribe 2" }).waitFor();
  const language = main.getByRole("button", { name: /^Language model:/ });
  const picker = main.getByRole("group", { name: "Choose a language model" });
  await language.click();
  await picker.getByRole("button", { name: "Spokenly Cleanup 1" }).click();
  assert.ok(await main.getByRole("switch", { name: "Write as an email" }).isDisabled(), "Cleanup 1 does not lay out emails");
  await language.click();
  await picker.getByRole("button", { name: "Claude", exact: true }).click();
  const search = picker.getByRole("textbox", { name: "Search models" });
  await search.fill("opus");
  assert.deepEqual(await picker.getByRole("list", { name: "Models" }).getByRole("button").allInnerTexts(), ["Claude Opus 5.5", "Use “opus”"]);
  await search.fill("");
  await picker.scrollIntoViewIfNeeded();
  await shot(page, "picker");
  await picker.getByRole("button", { name: /Claude Haiku 5\.5/ }).click();
  assert.deepEqual((await lastChange(page)).mode.language, { runsOn: "claude", model: "claude-haiku-5-5", thinking: "low" });
  await main.getByText("Your words are sent to Anthropic").waitFor();
  await main.getByRole("group", { name: "Thinking" }).getByRole("button", { name: "Medium" }).click();
  assert.equal((await lastChange(page)).mode.language.thinking, "medium");

  /* ---------- providers that are not ready ---------- */
  await language.click();
  await picker.getByRole("button", { name: /^Codex/ }).click();
  await picker.getByText("cannot find it").waitFor();
  await picker.getByRole("button", { name: /^Gemini/ }).click();
  await shot(page, "signed-out");
  await picker.getByRole("button", { name: "Sign in to Gemini" }).click();
  assert.deepEqual(await calls(page, "signIn"), [["gemini"]]);
  // Coming back from the browser looks again.
  await page.evaluate(() => { window.modesTest.signedIn(); window.dispatchEvent(new Event("focus")); });
  await picker.getByText("Antigravity keeps a copy").waitFor();
  await picker.getByRole("button", { name: /Gemini Helium/ }).click();
  await main.getByText("Your words are sent to Google").waitFor();
  assert.equal(await main.getByRole("group", { name: "Thinking" }).count(), 0);

  /* ---------- instructions ---------- */
  await language.click();
  await picker.getByRole("button", { name: "This device" }).click();
  await picker.getByRole("button", { name: "S1-mini" }).click();
  await main.getByRole("button", { name: "My instructions" }).click();
  // S1-mini only tidies, so a model that can do it takes over, and says what it needs.
  await main.getByText("S1-mini can only tidy, so this mode now uses Qwen 3.5 2B.").waitFor();
  await main.getByRole("button", { name: "Download 484 MB" }).click();
  assert.deepEqual(await calls(page, "downloadModels"), [["qwen2b"]]);
  await language.click();
  assert.ok(await picker.getByRole("button", { name: /S1-mini/ }).isDisabled(), "Cannot pick a model that only tidies");
  await language.click();
  const instructions = main.getByRole("textbox", { name: "Instructions" });
  await instructions.fill("Turn it into one to-do.");
  await instructions.blur();
  assert.equal((await lastChange(page)).mode.instructions, "Turn it into one to-do.");
  await shot(page, "instructions", { fullPage: true });

  // A name that was cleared comes back, and typing is saved on the way out.
  await name.fill("");
  await name.blur();
  assert.equal(await name.inputValue(), "Email");
  await name.fill("To-do");
  await main.getByRole("button", { name: "Dictation", exact: true }).click();
  await row("To-do").waitFor();
  assert.ok(await focused(row("To-do")), "Focus goes back to the mode");
  const saves = (await calls(page, "changeSetting")).length;

  /* ---------- deleting ---------- */
  await row("To-do").click();
  await name.fill("Gone");
  await main.getByRole("button", { name: "Delete mode" }).click();
  await page.getByRole("alertdialog").getByText("Dictation in Slack will use Everyday again.").waitFor();
  await page.getByRole("alertdialog").getByRole("button", { name: "Delete mode" }).click();
  await row("Everyday").waitFor();
  await page.waitForTimeout(700);
  assert.equal(await row("Gone").count(), 0);
  assert.ok((await calls(page, "changeSetting")).length > saves);
  assert.deepEqual(await lastChange(page), { kind: "deleteMode", id: 2 }, "No late save brings it back");
  await row("Everyday").click();
  assert.equal(await main.getByRole("button", { name: "Delete mode" }).count(), 0, "Everyday stays");
  // A change made elsewhere, as in the setup guide, shows and is not undone.
  await name.fill("Daily");
  await page.evaluate(() => window.modesTest.everyday({ voice: "cohere-v2" }));
  await main.getByRole("button", { name: "Voice model: Cohere Transcribe 2" }).waitFor();
  assert.equal(await name.inputValue(), "Daily", "Typing is kept");
  await main.getByRole("button", { name: "Casual", exact: true }).click();
  const { mode: merged } = await lastChange(page);
  assert.deepEqual([merged.name, merged.voice, merged.style.styling], ["Daily", "cohere-v2", "casual"]);
  await page.evaluate(() => window.modesTest.everyday({ name: "Everyday", voice: null, style: { styling: "semi-formal", structure: "lists", context: "general" } }));
  await main.getByRole("button", { name: "Dictation", exact: true }).click();

  /* ---------- command mode ---------- */
  // Picked on the Dictation page with the same buttons, and turned off from the picker.
  const command = main.getByRole("region", { name: "Command mode" });
  await command.getByRole("button", { name: "Language model: Off" }).click();
  await command.getByRole("button", { name: "Claude", exact: true }).click();
  await command.getByRole("button", { name: /Claude Haiku 5\.5/ }).click();
  assert.deepEqual(await lastChange(page), { kind: "commandModel", language: { runsOn: "claude", model: "claude-haiku-5-5", thinking: "low" } });
  await command.getByRole("button", { name: /^Language model:/ }).click();
  await command.getByRole("button", { name: "Off", exact: true }).click();
  assert.deepEqual(await lastChange(page), { kind: "commandModel", language: null });

  /* ---------- recent dictations ---------- */
  const recents = page.getByRole("complementary", { name: "Recent dictations" });
  await recents.getByText("Slack · Chat").waitFor();
  await recents.getByText("The language model did not write it: Claude took too long").waitFor();
  const again = recents.getByRole("combobox");
  // The choices say who would read the words, and choosing one sends nothing.
  const claude = { runsOn: "claude", model: "claude-haiku-5-5", thinking: "low" };
  await page.evaluate((language) => window.modesTest.everyday({ language }), claude);
  // The choices change once the page renders the new mode.
  await again.first().locator("option", { hasText: "· Sent to Anthropic" }).waitFor({ state: "attached" });
  assert.match((await again.first().getByRole("option").allInnerTexts()).join("\n"), /· Sent to Anthropic/);
  await again.first().focus();
  await page.keyboard.press("ArrowDown");
  assert.deepEqual(await calls(page, "writeAgain"), [], "The arrow keys only choose");
  await again.first().selectOption({ label: "Everyday · Sent to Anthropic" });
  await shot(page, "recents-chosen");
  await recents.getByRole("button", { name: "Write", exact: true }).click();
  assert.deepEqual(await calls(page, "writeAgain"), [[2, 0]]);
  await recents.getByText("Writing as Everyday…").waitFor();
  assert.ok(await again.last().isDisabled(), "One at a time");
  await page.evaluate(() => window.modesTest.patch({ dictations: window.modesTest.overview().dictations.map((d) => ({ ...d, again: d.id === 2 ? { kind: "copied" } : null })) }));
  await recents.getByText("Copied. Paste it where you want it.").waitFor();
  await page.evaluate(() => window.modesTest.patch({ dictations: window.modesTest.overview().dictations.map((d) => ({ ...d, again: d.id === 2 ? { kind: "notCopied" } : null })) }));
  await recents.getByText("Written, but Monday couldn’t use the clipboard.").waitFor();
  await shot(page, "recents");

  /* ---------- settings ---------- */
  await main.getByRole("button", { name: "Dictation settings" }).click();
  const settings = page.getByRole("dialog");
  await settings.getByRole("switch", { name: "Keep the mode I pick" }).click();
  assert.deepEqual(await lastChange(page), { kind: "keepPickedMode", on: true });
  await settings.getByRole("textbox", { name: "Search settings" }).fill("cleanup");
  assert.deepEqual(await settings.getByRole("navigation").getByRole("button").allInnerTexts(), ["Dictation\nCleanup", "Models\nDictation cleanup models"]);
  await settings.getByRole("textbox", { name: "Search settings" }).fill("antigravity");
  assert.deepEqual(await settings.getByRole("navigation").getByRole("button").allInnerTexts(), ["Providers\nAntigravity"]);
  await settings.getByRole("textbox", { name: "Search settings" }).fill("");
  await settings.getByRole("button", { name: "Providers", exact: true }).click();
  await settings.getByRole("heading", { name: "Providers", exact: true }).waitFor();
  await settings.getByRole("textbox", { name: "Ollama server URL" }).waitFor();
  await settings.getByText("Text goes to Anthropic").waitFor();
  await shot(page, "settings");
  await settings.getByRole("button", { name: "Dictation", exact: true }).click();
  await settings.getByRole("button", { name: "Open modes" }).click();
  await settings.waitFor({ state: "detached" });
  await page.close();

  /* ---------- the setup guide and a provider ---------- */
  for (const [everyday, act, saved] of [
    // It shows the provider in use, and keeps it unless told otherwise.
    [{ language: claude }, async (guide) => {
      assert.ok(await guide.getByRole("radio", { name: /Claude Haiku 5\.5 \(Claude\).*Sent to Anthropic/ }).isChecked());
    }, []],
    [{ language: claude }, (guide) => guide.getByRole("radio", { name: /^S1-mini/ }).check(),
      [["tidy", s1]]],
    // One that was left behind is not used again without saying so.
    [{ language: claude, way: "exact" }, async (guide) => {
      await guide.getByRole("button", { name: /^Tidy dictation/ }).click();
      assert.ok(await guide.getByRole("radio", { name: /^S1-mini/ }).isChecked());
      assert.equal(await guide.getByRole("radio", { name: /Claude/ }).count(), 0);
    }, [["tidy", s1]]],
  ]) {
    const guided = await newPage({ viewport: { width: 1100, height: 900 } });
    await guided.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
    await guided.goto(server.resolvedUrls.local[0]);
    await guided.getByRole("tab", { name: "Dictation", exact: true }).waitFor();
    await guided.evaluate((more) => { window.modesTest.everyday(more); window.modesTest.patch({ showWelcome: true }); }, everyday);
    const guide = guided.getByRole("dialog");
    for (let step = 0; step < 3; step++) await guide.getByRole("button", { name: "Next", exact: true }).click();
    await act(guide);
    await shot(guided, `guide-${saved.length === 0 ? "provider" : everyday.way ?? "tidy"}`);
    await guide.getByRole("button", { name: "Next", exact: true }).click();
    await guide.getByRole("button", { name: "Open Monday", exact: true }).click();
    await guided.waitForFunction(() => window.modesTest.calls.some(([name, change]) => name === "changeSetting" && change.kind === "setupCompleted"));
    const saves = (await calls(guided, "changeSetting")).map(([change]) => change).filter(({ kind }) => kind === "saveMode");
    assert.deepEqual(saves.map(({ mode }) => [mode.way, mode.language]), saved);
    await guided.close();
  }

  /* ---------- a narrow window, and dark ---------- */
  for (const [label, width] of [["compact", 820], ["phone", 390], ["narrowest", 320]]) {
    const small = await newPage({ viewport: { width, height: 800 }, colorScheme: "dark" });
    await small.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
    await small.goto(server.resolvedUrls.local[0]);
    await small.getByRole("tab", { name: "Dictation", exact: true }).click();
    await small.getByRole("heading", { name: "Modes", exact: true }).waitFor();
    await fits(small);
    const tops = await small.locator(".mode-list > li").evaluateAll((rows) => rows.map((row) => row.getBoundingClientRect()).map(({ left, top }) => [left, top]));
    assert.ok(tops[0][0] === tops[1][0] && tops[0][1] < tops[1][1], `${label}: modes are listed downwards`);
    await shot(small, `${label}-list`);
    await small.getByRole("main").getByRole("button", { name: /^Chat/ }).click();
    await small.getByRole("button", { name: /^Language model:/ }).click();
    await small.getByRole("button", { name: /^Gemini/ }).click();
    await small.getByRole("button", { name: "Sign in to Gemini" }).waitFor();
    await fits(small);
    const clipped = await small.evaluate(() => [...document.querySelectorAll(".mode-editor *")]
      .filter((el) => el.scrollWidth > el.clientWidth + 1 && !["INPUT", "SELECT", "TEXTAREA"].includes(el.tagName) && getComputedStyle(el).display !== "inline" && !el.closest("svg, .pickbtn, .model-choice"))
      .map((el) => el.className || el.tagName));
    assert.deepEqual(clipped, [], `${label}: nothing is cut off`);
    await small.getByRole("button", { name: "Sign in to Gemini" }).scrollIntoViewIfNeeded();
    await shot(small, `${label}-picker`);
    await small.close();
  }

  /* ---------- the overlay ---------- */
  const overlay = await newPage({ viewport: { width: 560, height: 120 } });
  await overlay.addInitScript(() => {
    const handlers = new Map();
    let next = 1;
    window.overlayTest = { calls: [], css: { themes: [], snippets: [] }, emit: (event, payload) => { for (const [id, name] of handlers) if (name === event) window[`_${id}`]({ event, id, payload }); } };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback: (callback) => { const id = next++; window[`_${id}`] = callback; return id; },
      invoke: async (command, args) => {
        if (command === "plugin:event|listen") { handlers.set(args.handler, args.event); return args.handler; }
        if (command === "overlay") return null;
        if (command === "user_css") return structuredClone(window.overlayTest.css);
        if (!command.startsWith("plugin:")) window.overlayTest.calls.push([command, args]);
      },
    };
  });
  await overlay.goto(new URL("overlay.html", server.resolvedUrls.local[0]).href);
  await overlay.waitForFunction(() => document.readyState === "complete");
  await overlay.waitForTimeout(300);
  const chat = { id: 1, name: "Chat", way: "tidy", why: "app", app: "slack.exe", to: "thisDevice" };
  const choices = [{ id: 0, name: "Everyday", apps: [], to: "thisDevice" }, { id: 1, name: "Chat", apps: ["slack.exe", "Discord.exe"], to: "thisDevice" },
    { id: 2, name: "Email", apps: ["OUTLOOK.EXE"], to: "anthropic" }];
  const show = async (pill, more = {}, height = 120) => {
    await overlay.setViewportSize({ width: 560, height });
    await overlay.evaluate((view) => window.overlayTest.emit("pill", view),
      { pill, escape: true, holdToTalk: true, at: "bottom", mode: chat, choices: null, changeKeys: "Ctrl+Alt+S", ...more });
  };
  const listening = { kind: "listening", handsFree: false, loading: false };
  const inside = async (name) => {
    const cut = await overlay.evaluate(() => [...document.querySelectorAll(".pill, .modelist, .pill .end, .pill button")]
      .filter((el) => { const r = el.getBoundingClientRect(), p = el.closest(".pill, .modelist").getBoundingClientRect();
        return r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight || r.right > p.right + 1; }).map((el) => el.className));
    assert.deepEqual(cut, [], `${name}: all of it fits the window`);
    await shot(overlay, `overlay-${name}`);
  };
  const chip = overlay.getByRole("button", { name: "Mode: Chat" });
  await show(listening);
  await chip.waitFor();
  const before = await overlay.locator(".pill").boundingBox();
  await inside("listening");
  await chip.click();
  assert.deepEqual(await overlay.evaluate(() => window.overlayTest.calls), [["list_modes", {}]]);

  await show(listening, { choices }, 480);
  await overlay.getByText("Picked for Slack").waitFor();
  await overlay.getByText("Ctrl+Alt+S for the next one. Keep talking.").waitFor();
  const after = await overlay.locator(".pill").boundingBox();
  assert.equal(after.y - 360, before.y, "The pill stays where it was while the list opens above it");
  await inside("list");
  await overlay.getByRole("button", { name: /Email/ }).click();
  assert.deepEqual(await overlay.evaluate(() => window.overlayTest.calls.at(-1)), ["pick_mode", { mode: 2 }]);
  await show(listening, { choices, at: "top", mode: { ...chat, id: 2, name: "Email", to: "anthropic", why: "picked" } }, 480);
  await overlay.getByText("Just this time").waitFor();
  assert.equal((await overlay.locator(".pill").boundingBox()).y, before.y, "At the top, the list opens below");
  await inside("list-top");
  const many = Array.from({ length: 20 }, (_, id) => ({ id, name: id === 19 ? "The last mode, with a very long name" : `Mode ${id}`, apps: [], to: "thisDevice" }));
  await show(listening, { choices: many, mode: { ...chat, id: 19, name: many[19].name, why: "picked" } }, 480);
  await overlay.getByRole("button", { name: /The last mode/ }).last().waitFor();
  assert.ok(await overlay.locator('.modelist [aria-current]').evaluate((el) => {
    const r = el.getBoundingClientRect(), list = el.closest("ul").getBoundingClientRect();
    return r.top >= list.top - 1 && r.bottom <= list.bottom + 1;
  }), "A long list scrolls to the mode in use");
  await inside("long-list");

  await show({ kind: "listening", handsFree: true, loading: true }, { holdToTalk: false, mode: { ...chat, name: "The last mode, with a very long name", to: "anthropic" } });
  await overlay.getByText("loading the model").waitFor();
  await inside("widest");
  await show({ kind: "writing" }, { mode: { ...chat, name: "To-do", way: "instructions", to: "openAi" } });
  await overlay.getByText("Writing as To-do…").waitFor();
  await overlay.getByText("Sent to OpenAI").waitFor();
  await inside("writing");
  await show({ kind: "writing" });
  await overlay.getByText("Tidying up as Chat…").waitFor();
  await show({ kind: "pasted", words: 12, asHeard: false });
  await overlay.getByText("Paste sent · 12 words").waitFor();
  await inside("pasted");
  await show({ kind: "pasted", words: 12, asHeard: true });
  await overlay.getByText("Pasted as you said it · 12 words").waitFor();
  await inside("as-heard");

  // Each pill has the look chosen in the main window by then: the theme, the accent colour and the person's CSS.
  const look = () => overlay.evaluate(() => {
    const of = (selector) => getComputedStyle(document.querySelector(selector));
    return { pill: of(".pill").backgroundColor, text: of(".pill").color, bars: of(".bars i").backgroundColor, page: [of("html").backgroundColor, of("body").backgroundColor, of("body").backgroundImage] };
  });
  const choose = (appearance, css = { themes: [], snippets: [] }) => overlay.evaluate(([chosen, files]) => {
    localStorage.setItem("monday.appearance.v3", JSON.stringify(chosen));
    window.overlayTest.css = files;
  }, [appearance, css]);
  const clear = ["rgba(0, 0, 0, 0)", "rgba(0, 0, 0, 0)", "none"];
  for (const [mode, theme, pill, text] of [
    ["light", "Default", "rgb(255, 255, 255)", "rgb(40, 40, 40)"],
    ["dark", "Nightfox", "rgb(25, 35, 48)", "rgb(205, 206, 207)"],
    ["light", "Expresso", "rgb(246, 241, 231)", "rgb(44, 37, 29)"],
  ]) {
    await choose({ mode, theme });
    await show(listening);
    const { bars, ...rest } = await look();
    assert.deepEqual(rest, { pill, text, page: clear }, `The overlay has ${theme}`);
    await inside(`${theme}-${mode}`);
  }
  await show(listening, { choices }, 480);
  await inside("list-Expresso");
  // The person's own theme may colour the page, and the window around the pill still stays clear.
  await choose({ mode: "dark", theme: "Mine", accent: "#ffd000", snippets: ["ink"] }, {
    themes: [{ name: "Mine", author: null, css: ".theme-dark { --background-primary: rgb(1, 40, 3); } body { background: red; }" }],
    snippets: [{ name: "ink", css: ".theme-dark { --text-normal: rgb(200, 255, 200); }" }],
  });
  await show(listening);
  await overlay.waitForFunction(() => getComputedStyle(document.querySelector(".pill")).backgroundColor === "rgb(1, 40, 3)");
  const mine = await look();
  assert.deepEqual([mine.text, mine.page], ["rgb(200, 255, 200)", clear]);
  assert.notEqual(mine.bars, "rgb(182, 160, 255)", "The accent colour reaches the overlay");

  /* ---------- on a Mac ---------- */
  await onMac(overlay);
  await overlay.reload();
  await overlay.waitForTimeout(300);
  await choose({ mode: "light", theme: "Default" });
  await show(listening, { choices }, 480);
  await overlay.getByText("⌃⌥S for the next one. Keep talking.").waitFor();
  await show({ kind: "notAllowed" });
  await overlay.getByText("Allow Monday in System Settings → Privacy & Security → Accessibility.").waitFor();
  await inside("mac-not-allowed");
  const mac = await open({ viewport: { width: 1280, height: 1000 } }, true);
  await mac.getByRole("main").getByRole("button", { name: "Dictation settings" }).click();
  const macSettings = mac.getByRole("dialog");
  const pasteKey = macSettings.getByRole("combobox", { name: "Paste key", exact: true });
  assert.deepEqual(await pasteKey.locator("option").allInnerTexts(), ["⌘V", "Copy only"]);
  await shot(mac, "mac-settings");

  assert.deepEqual(errors, []);
  console.log("Modes UI passed: list, adding, moving an app, style, models, providers not ready, instructions, deleting, writing again, settings, the setup guide with a provider, narrow widths, the overlay with its list and the theme, and a Mac's keys.");
} finally {
  await browser?.close();
  await server.close();
}
