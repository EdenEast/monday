// Automated end-to-end check of monday on Windows. Runs the built app on
// a fresh folder, with the real models and synthetic speech replayed from WAV
// files. No microphone, speaker or existing meeting is touched.
//
//   node verify/verify.mjs --models <folder with downloaded models> [--exe <path>] [--out <folder>]
//
// The models are copied (~850 MB) into --out (default: %TEMP%\monday-verify).
// It briefly registers Ctrl+Alt+Shift+F8 to F10 and presses some of them, so
// leave the machine alone while it runs (about two minutes).
import { spawn } from "node:child_process";
import { once } from "node:events";
import fs from "node:fs";
import { createServer } from "node:http";
import os from "node:os";
import path from "node:path";
import { parseArgs } from "node:util";
import { launch, powershell, sleep, until } from "./app.mjs";

const { values: options } = parseArgs({ options: {
  models: { type: "string" },
  exe: { type: "string", default: path.join(import.meta.dirname, "../../../target/debug/monday.exe") },
  out: { type: "string", default: path.join(os.tmpdir(), "monday-verify") },
} });
// The default speech model, diarization and voice detection: all a run uses.
const needed = ["speech/parakeet-ultra", "diar", "vad"];
if (!options.models || !fs.existsSync(path.join(options.models, "speech/parakeet-ultra/parakeet-ultra-Q8_0.gguf"))) {
  console.error("Pass --models <folder>: the models folder that `monday-cli models download` fills.");
  process.exit(2);
}
const out = path.resolve(options.out);
const data = path.join(out, "data");
const file = (name) => path.join(out, name);
for (const old of ["data", "webview", "app.log", "vault"]) fs.rmSync(file(old), { recursive: true, force: true });
fs.mkdirSync(data, { recursive: true });
for (const folder of needed) {
  fs.cpSync(path.join(options.models, folder), path.join(data, "models", folder), { recursive: true });
}

// Exercise the real Ollama adapter with deterministic replies on a private port.
const notesRequests = [];
const ollama = createServer(async (request, response) => {
  response.setHeader("Content-Type", "application/json");
  const reply = (body) => response.end(JSON.stringify(body));
  if (request.url === "/api/tags") {
    return reply({ models: [{ name: "test-notes" }] });
  }
  if (request.url !== "/api/chat") {
    response.statusCode = 404;
    return reply({ error: "Unknown endpoint" });
  }
  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  const { model, messages, format } = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  // The template decides the sections; the first three get the summary, decisions and actions.
  const [summary, decisions, actions] = format.required;
  const transcript = messages.find(({ role }) => role === "user").content;
  notesRequests.push({ model, transcript });
  await sleep(500);
  if (notesRequests.length === 1) {
    response.statusCode = 503;
    return reply({ error: "Test provider unavailable" });
  }
  const source = (phrase) => Number(transcript.split("\n").find((line) =>
    line.startsWith("[") && line.toLowerCase().includes(phrase))?.match(/^\[(\d+)\]/)?.[1]);
  const pilot = source("pilot program");
  const kickoff = source("kickoff");
  const notes = /cardboard/i.test(transcript)
    ? { [summary]: ["Warehouse inventory reviewed."], [decisions]: [], [actions]: ["Order cardboard boxes."] }
    : {
      [summary]: [{ text: "The team reviewed the launch budget.", sources: [pilot, kickoff] }],
      [decisions]: [{ text: "The pilot starts Monday.", sources: [pilot] }],
      [actions]: ["Send the meeting notes."],
    };
  return reply({ message: { content: JSON.stringify(notes) } });
});
ollama.listen(0, "127.0.0.1");
await once(ollama, "listening");
ollama.unref();
fs.writeFileSync(path.join(data, "settings.json"), JSON.stringify({
  hotkey: "Ctrl+Alt+Shift+F8", pause_hotkey: "Ctrl+Alt+Shift+F9", export_folder: file("vault"), theme: "dark",
  ollama_url: `http://127.0.0.1:${ollama.address().port}`,
}));

// Two remote voices on the system track, and one at the microphone.
powershell(`
Add-Type -AssemblyName System.Speech
$v = New-Object System.Speech.Synthesis.SpeechSynthesizer
$names = @($v.GetInstalledVoices() | ForEach-Object { $_.VoiceInfo.Name })
$a = $names[0]; $b = $names[-1]
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(48000, 'Sixteen', 'Mono')
function Say($file, $parts) {
  $v.SetOutputToWaveFile($file, $format)
  foreach ($p in $parts) {
    $line = New-Object System.Speech.Synthesis.PromptBuilder
    $line.AppendBreak([TimeSpan]::FromMilliseconds($p[0])); $line.StartVoice($p[1]); $line.AppendText($p[2]); $line.EndVoice()
    $v.Speak($line)
  }
  $v.SetOutputToNull()
}
Say '${file("mic.wav")}' @(@(500, $a, 'Good morning everyone. Shall we start with the launch budget?'), @(16000, $a, 'Great. I will send the meeting notes to everybody this afternoon.'))
Say '${file("system.wav")}' @(@(6000, $b, 'The launch budget is approved. We can start the pilot program on Monday.'), @(1500, $a, 'I have a question about the customer interviews. When will they begin?'), @(8000, $b, 'They begin next week, right after the kickoff meeting.'))
Say '${file("Warehouse memo.wav")}' @(,@(300, $b, 'This is a voice memo about the warehouse inventory. Remember to order more cardboard boxes.'))
`);

const win32 = `
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class W {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  static string Text(IntPtr h) { var s = new StringBuilder(256); GetWindowText(h, s, 256); return s.ToString(); }
  public static IntPtr Find(uint pid, string cls, string title, bool visible) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && (cls == "" || Class(h) == cls) && (title == "" || Text(h) == title) && (!visible || IsWindowVisible(h))) { found = h; return false; }
      return true; }, IntPtr.Zero);
    return found;
  }
  public static bool Choose(IntPtr dialog, string path) {
    IntPtr edit = IntPtr.Zero, ok = IntPtr.Zero;
    EnumChildWindows(dialog, (h, l) => { int id = GetDlgCtrlID(h); string c = Class(h);
      if (c == "Edit" && (id == 1148 || id == 1001 || id == 1152)) edit = h;
      if (c == "Button" && id == 1) ok = h; return true; }, IntPtr.Zero);
    if (edit == IntPtr.Zero || ok == IntPtr.Zero) return false;
    SendMessage(edit, 0x000C, IntPtr.Zero, path);
    PostMessage(ok, 0x00F5, IntPtr.Zero, IntPtr.Zero);
    return true;
  }
  public static void Chord(byte key) {
    byte[] mods = { 0x11, 0x12, 0x10 };
    foreach (var m in mods) keybd_event(m, 0, 0, UIntPtr.Zero);
    keybd_event(key, 0, 0, UIntPtr.Zero); keybd_event(key, 0, 2, UIntPtr.Zero);
    foreach (var m in mods) keybd_event(m, 0, 2, UIntPtr.Zero);
  }
}
'@
`;
const windowShown = (pid) => powershell(`${win32} [W]::Find(${pid}, '', 'Monday', $true) -ne [IntPtr]::Zero`) === "True";
const chord = (vk) => powershell(`${win32} [W]::Chord(${vk})`);
/** Answers the native file dialog with this title. */
const choose = (pid, title, chosen) => until(`the "${title}" dialog`, () => powershell(`${win32}
  $d = [W]::Find(${pid}, '#32770', '${title}', $true)
  if ($d -ne [IntPtr]::Zero) { Start-Sleep -Milliseconds 600; [W]::Choose($d, '${chosen}') }`) === "True", 20);

async function select(selector, value) {
  await app.evaluate(`(() => {
    const select = document.querySelector(${JSON.stringify(selector)});
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(select, ${JSON.stringify(value)});
    select.dispatchEvent(new Event("change", { bubbles: true }));
  })()`);
}

let failures = 0;
async function check(name, body) {
  try {
    await body();
    console.log(`PASS  ${name}`);
  } catch (error) {
    failures += 1;
    console.log(`FAIL  ${name}: ${error.message}`);
    await app.shot(file(`fail-${failures}.png`)).catch(() => {});
  }
}
function same(actual, expected) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) throw new Error(`got ${JSON.stringify(actual)}, wanted ${JSON.stringify(expected)}`);
}
const settings = () => JSON.parse(fs.readFileSync(path.join(data, "settings.json"), "utf8"));
const vault = () => (fs.existsSync(file("vault")) ? fs.readdirSync(file("vault")) : []);
const idle = () => until("processing to finish", async () => !(await app.has("Processing")), 60);
const closedDialog = () => until("the dialog to close", async () => (await app.evaluate(`[...document.querySelectorAll(".dialog")].filter((d) => d.getClientRects().length).length`)) === 0);
/** Whether something matching `selector` is laid out and visible on screen. */
const onScreen = (selector) => app.evaluate(`[...document.querySelectorAll(${JSON.stringify(selector)})].some((e) => e.checkVisibility({ visibilityProperty: true }))`);
/** Presses one option of a Reading setting. */
const pickReading = (group, option) => app.press(`.seg[aria-label='${group}'] button`, option);
/** Presses one of Appearance's light or dark options. */
const pickTheme = (option) => app.press(`.theme-choices button`, option);
/** The theme, the reading variables, and how the Reading preview and the transcript's text look. */
const readingLooks = () => app.evaluate(`(() => {
  const root = document.documentElement;
  const text = (selector) => {
    const style = getComputedStyle(document.querySelector(selector));
    return { size: style.fontSize, leading: style.lineHeight, atkinson: style.fontFamily.includes("Atkinson"), measure: parseFloat(style.maxWidth) };
  };
  return {
    theme: [root.dataset.theme, getComputedStyle(document.body).backgroundColor, document.querySelector('meta[name="theme-color"]').content],
    vars: ["--read-size", "--read-leading", "--read-measure"].map((name) => root.style.getPropertyValue(name)),
    preview: document.querySelector(".rpreview p") && text(".rpreview p"),
    line: text(".line-body p"),
  };
})()`);
/** Opens Settings on one of its pages. */
async function openSettings(page) {
  await app.press(".ribbon [aria-label='Settings']");
  if (page) await app.press(".dnav button", page);
}
async function closeSettings() {
  await app.press(".dialog-close");
  await closedDialog();
}
/** Runs `body` in a phone-sized window. */
async function narrow(body) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: 440, height: 760, deviceScaleFactor: 1, mobile: false });
  try {
    await body();
  } finally {
    await app.send("Emulation.clearDeviceMetricsOverride");
  }
}
const ctrlK = () => app.key("k", { code: "KeyK", modifiers: 2, keyCode: 75 });
const searchFocused = () => app.evaluate(`document.activeElement?.getAttribute("aria-label") === "Search meetings"`);

const run = { exe: options.exe, data, mic: file("mic.wav"), system: file("system.wav") };
let app = await launch(run);

await check("an empty library prepares a new meeting", async () => {
  await app.shows("Nothing is recorded until you start", ".prepare");
  same(await onScreen(".prepare-acts .btn.primary"), true);
});
await check("a phone-sized window hides the drawer and keeps Start recording and Settings in reach", () => narrow(async () => {
  await app.shows("Start recording", ".prepare");
  same(await onScreen(".prepare-acts .btn.primary"), true);
  same(await onScreen(".library"), false);
  // Settings live in the left drawer at phone width.
  await app.press(".mainbar [aria-label='Show Meetings']");
  await until("the drawer", () => onScreen(".library"));
  await app.press(".library [aria-label='Settings']");
  same(await onScreen(".dialog.settings"), true);
  await closeSettings();
  await app.press("[aria-label='Close Meetings']");
}));
await check("a recording shows its transcript live and keeps prepared notes", async () => {
  await app.type("[aria-label='Notes for the next meeting']", "Agenda: check pilot");
  await app.press(".prepare-acts .btn.primary", "Start recording");
  await app.shows("Recording", ".recstrip");
  await app.shows("Recording", ".livepanel");
  await app.shows("launch budget", ".transcript", 40);
  same(await app.evaluate(`document.querySelector("[aria-label='My notes']")?.innerText?.trim()`), "Agenda: check pilot");
  await app.shot(file("live.png"));
});
await check("pausing stops the clock and marks the transcript", async () => {
  await app.press(".recstrip button", "Pause");
  await app.shows("Paused", ".recstrip");
  await app.shows("Paused", ".livepanel");
  await app.shows("Paused here", ".transcript");
  const before = await app.text(".recstrip [aria-label='Elapsed time']");
  await sleep(2200);
  same(await app.text(".recstrip [aria-label='Elapsed time']"), before);
  await app.press(".recstrip button", "Resume");
  await app.shows("Paused for 00:0", ".transcript");
});
await check("the second remote voice appears live", () => app.shows("customer interviews", ".transcript", 40));
await check("stopping processes the meeting into named voices", async () => {
  await app.shows("meeting notes", ".transcript", 40);
  await app.shows("kickoff", ".transcript", 40);
  await app.press(".recstrip button", "Stop");
  await until("the recording strip to clear", async () => !(await onScreen(".recstrip")));
  await app.shows("Record", ".mainbar");
  await idle();
  await app.shows("Speaker 1", ".transcript");
  await app.shows("Speaker 2", ".transcript");
  await app.shot(file("ready.png"));
});
await check("a ready meeting is saved into the export folder with My notes", () => until("the export", () => vault().some((name) => {
  if (!name.endsWith("Meeting 1.md")) return false;
  const text = fs.readFileSync(path.join(file("vault"), name), "utf8");
  return text.includes("## My notes") && text.includes("Agenda: check pilot");
})));

await check("a meeting can be renamed in place", async () => {
  await app.type("[aria-label='Meeting title']", "Budget review");
  await app.key("Enter");
  await app.shows("Budget review", "h1");
  await app.shows("Budget review", ".library");
});
await check("a line can move to another speaker and back", async () => {
  const named = () => app.evaluate(`[...document.querySelectorAll(".line")].filter((l) => l.innerText.includes("Speaker 2")).length`);
  const before = await named();
  await app.press(".speaker-name", "Speaker 1");
  await app.press(".move-to .btn", "Speaker 2");
  await until("the line to move", async () => (await named()) === before + 1);
  await app.press(".speaker-name", "Speaker 2");
  await app.press(".move-to .btn", "Speaker 1");
  await until("the line to move back", async () => (await named()) === before);
});
await check("a speaker can be named, then merged", async () => {
  await app.press(".mh-people-btn");
  await app.type("[aria-label='Name of Speaker 1']", "Ada Lovelace");
  await app.key("Enter");
  await app.shot(file("speakers.png"));
  await app.press("#panel-speakers .panel-tab", "Transcript");
  await app.shows("Ada Lovelace", ".transcript");
  await app.press(".mh-people-btn");
  await app.evaluate(`(() => { const s = document.querySelector("[aria-label='Merge Speaker 2 into']");
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(s, s.options[1].value); s.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  await until("the merge", () => app.evaluate(`!document.querySelector("[aria-label='Merge Speaker 2 into']")`));
  await app.press("#panel-speakers .panel-tab", "Transcript");
  await until("the merge in the transcript", async () => !(await app.has("Speaker 2", ".transcript")));
});

await check("the transcript copies with names, times, and My notes", async () => {
  await app.evaluate(`navigator.clipboard.writeText = async (text) => { window.copied = text; }`);
  await app.press(".copy-button");
  await until("the copy", () => app.evaluate("window.copied"));
  const copied = await app.evaluate("window.copied");
  if (!copied.includes("Ada Lovelace: ") || !copied.startsWith("Budget review") || !copied.includes("Agenda: check pilot")) throw new Error(copied);
  await app.press("[aria-label='Meeting actions']");
  await app.press("[role='menuitem']", "Copy as Markdown");
  await until("the Markdown", () => app.evaluate(`window.copied.startsWith("# Budget review")`));
});
await check("the transcript saves as plain text through the file dialog", async () => {
  const saved = file("saved.txt");
  fs.rmSync(saved, { force: true });
  await app.press("[aria-label='Meeting actions']");
  await app.press("[role='menuitem']", "Save as");
  await choose(app.pid, "Save the transcript", saved);
  await until("the file", () => fs.existsSync(saved));
  if (!fs.readFileSync(saved, "utf8").startsWith("Budget review\n")) throw new Error("not plain text");
});
await check("notes can be configured, retried, and written into the meeting and its export", async () => {
  const ollamaCard = ".choices .choice:first-child";
  await app.press(".notes-tools button", "Set up notes");
  for (const [choice, provider, recipient] of [["claude", "Claude", "Anthropic"], ["codex", "Codex", "OpenAI"]]) {
    await app.press(".choice-head", provider);
    await until(`${provider} to be chosen`, () => settings().notes === choice);
    await app.shows(`Transcript is sent to ${recipient}`, ".choice.on");
    // The Ollama card speaks for Ollama, not the provider chosen.
    if (await app.has(recipient, ollamaCard)) throw new Error(`the Ollama card names ${recipient}`);
    await closeSettings();
    await app.shows(`Send to ${provider}`, ".notes-tools");
    await app.shows(`Sends this transcript to ${recipient}.`, ".notes-tools");
    await openSettings("Meeting notes");
  }
  await app.press(".choice-head", "Ollama");
  await until("the Ollama model list", () => app.count("[aria-label='Ollama model'] option[value='test-notes']"));
  await select("[aria-label='Ollama model']", "test-notes");
  await until("the provider and model to be saved", () => settings().notes === "ollama" && settings().ollama_model === "test-notes");
  await app.shows("Transcript stays on this device", ollamaCard);
  await closeSettings();
  same(notesRequests.length, 0);
  await app.press(".notes-tools button", "Write notes");
  await app.shows("Writing notes", ".notes-tools");
  await app.shows("Test provider unavailable", ".notes-tools");
  await app.press(".notes-tools button", "Write notes");
  await app.shows("The team reviewed the launch budget.", ".written");
  await app.shows("The pilot starts Monday.", ".written");
  await app.shows("Send the meeting notes.", ".written");
  await app.shows("test-notes (Ollama)", ".written");
  await app.shows("Rewrite notes", ".notes-tools");
  await app.press(".recap-copy", "Copy recap");
  await until("the recap", () => app.evaluate(`window.copied.includes("The pilot starts Monday.")`));
  const recap = await app.evaluate("window.copied");
  if (!recap.startsWith("Budget review\n") || recap.includes("Ada Lovelace:") || recap.includes("test-notes") || recap.includes("Agenda: check pilot")) {
    throw new Error(recap);
  }
  same(notesRequests.map(({ model }) => model), ["test-notes", "test-notes"]);
  const { transcript } = notesRequests[1];
  if (!transcript.includes("Ada Lovelace:") || !/launch budget/i.test(transcript)) throw new Error("missing labelled transcript");
  await until("the export to include the notes", () => vault().some((name) =>
    fs.readFileSync(path.join(file("vault"), name), "utf8").includes("The pilot starts Monday.")));

  await openSettings("Meeting notes");
  await app.press("[role='switch'][aria-label='Write notes automatically']");
  await until("automatic notes to be saved", () => settings().auto_notes);
  await closeSettings();
});
await check("Ctrl+K does nothing while a dialog is open", async () => {
  await openSettings();
  await ctrlK();
  same(await searchFocused(), false);
  same(await onScreen(".dialog.settings"), true);
  await closeSettings();
});
await check("note templates can be added, edited, restored, picked for a meeting and deleted", async () => {
  const templates = () => app.evaluate(`[...document.querySelectorAll(".template-list li span")].map((e) => e.textContent).join()`);
  const builtIn = "General,1:1,Job interview,Design review";
  const listed = (names) => until(`the templates ${names}`, async () => (await templates()) === names);
  const promptOf = () => app.evaluate(`document.querySelector(".template-editor textarea")?.value ?? ""`);
  const oneOnOne = path.join(data, "note-templates", "one-on-one.md");
  await openSettings("Templates");
  await listed(builtIn);

  // A built-in prompt. Unsaved changes are not lost without asking.
  await app.press("[aria-label='Edit 1:1']");
  await until("the prompt", async () => (await promptOf()).includes("one-on-one conversation"));
  await app.type(".template-editor textarea", "Only blockers, please.");
  await app.shows("the transcript goes at the end", ".template-editor");
  await app.press(".template-editor .btn", "Cancel");
  await app.shows("Discard your changes?", "[role='alertdialog']");
  await app.press("[role='alertdialog'] .btn", "Cancel");
  same(await promptOf(), "Only blockers, please.");
  // Another page asks first too.
  await app.press(".dnav button", "Reading");
  await app.shows("Discard your changes?", "[role='alertdialog']");
  await app.press("[role='alertdialog'] .btn", "Cancel");
  same(await promptOf(), "Only blockers, please.");
  await app.press(".template-editor .btn.primary", "Save");
  await until("the prompt to be saved", () => fs.existsSync(oneOnOne));
  same(fs.readFileSync(oneOnOne, "utf8"), "Only blockers, please.\n");
  await app.press("[aria-label='Edit 1:1']");
  await until("the saved prompt", async () => (await promptOf()).includes("Only blockers"));
  await app.press(".template-editor .btn", "Restore default");
  same(fs.existsSync(oneOnOne), true);
  await app.press(".template-editor .btn.primary", "Save");
  await until("the default to be restored", () => !fs.existsSync(oneOnOne));

  // A new one, made the default and used for a meeting.
  await app.press(".settings .btn", "New template");
  await app.type(".template-editor input", "Budget: calls");
  await app.type(".template-editor textarea", "List every amount.");
  await app.press(".placeholders button", "{{TRANSCRIPT}}");
  await until("the placeholder", async () => (await promptOf()).includes("{{TRANSCRIPT}}"));
  await app.press(".template-editor .btn.primary", "Save");
  await listed(`${builtIn},Budget: calls`);
  const id = await app.evaluate(`[...document.querySelectorAll("[aria-label='Default template'] option")].find((o) => o.textContent === "Budget: calls").value`);
  await closeSettings();
  same(await app.evaluate(`document.querySelector("[aria-label='Notes template']").value`), "general");
  await select("[aria-label='Notes template']", id);
  await app.press(".notes-tools button", "Rewrite notes");
  await app.shows("· Budget: calls", ".notes-src");
  const { transcript } = notesRequests.at(-1);
  if (!transcript.includes("List every amount.") || !/launch budget/i.test(transcript)) throw new Error(transcript);

  // Its notes outlive it.
  await openSettings("Templates");
  await app.press("[aria-label='Edit Budget: calls']");
  await app.press(".template-editor .btn", "Delete template");
  await app.press("[role='alertdialog'] .danger", "Delete template");
  await listed(builtIn);
  await closeSettings();
  await app.shows("The pilot starts Monday.", ".written");
  same(await app.evaluate(`document.querySelector("[aria-label='Notes template']").value`), "general");
});
await check("the transcript panel docks on the right, resizes, and reopens at the new width", async () => {
  const width = (selector) => app.evaluate(`document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect().width`);
  const separator = "[aria-label='Resize the right sidebar']";
  const initial = await width("#panel-transcript");
  const mainWidth = await width(".main-col");
  same(await app.evaluate(`document.querySelector(".main-col").getBoundingClientRect().right <=
    document.querySelector("#panel-transcript").getBoundingClientRect().left + 1 &&
    !document.querySelector(".transcript").textContent.includes("The pilot starts Monday.")`), true);

  const { x, y } = await app.evaluate(`(() => {
    const rect = document.querySelector(${JSON.stringify(separator)}).getBoundingClientRect();
    return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
  })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: x - 60, y, button: "left", buttons: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: x - 60, y, button: "left", clickCount: 1 });
  await until("the right panel to grow by 60 pixels", async () => Math.round(await width("#panel-transcript")) === Math.round(initial + 60));
  same(Math.round(await width(".main-col")), Math.round(mainWidth - 60));
  await app.key("ArrowRight", { keyCode: 39 });
  same(Math.round(await width("#panel-transcript")), Math.round(initial + 40));

  await app.press("[aria-label='Close Transcript']");
  same(await width("#panel-transcript"), 0);
  same(await app.evaluate(`document.activeElement?.matches("[data-toggles='right']")`), true);
  same(await width(".main-col") > mainWidth, true);
  await app.press("[data-toggles='right']");
  same(Math.round(await width("#panel-transcript")), Math.round(initial + 40));
  await app.shows("launch budget", ".transcript");
  // Escape inside the panel closes it too, and focus goes back to its toggle.
  await app.evaluate(`document.querySelector("#panel-transcript .transcript").focus()`);
  same(await app.evaluate(`!document.querySelector("#panel-transcript").hidden`), true);
  await app.key("Escape");
  same(await app.evaluate(`document.querySelector("#panel-transcript").hidden`), true);
  same(await app.evaluate(`document.activeElement?.matches("[data-toggles='right']")`), true);
  await app.press("[data-toggles='right']");

  await app.press(separator);
  await app.key("End", { keyCode: 35 });
  same(await app.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"), true);
  await app.key("Home", { keyCode: 36 });
  same(await width(".main-col") > mainWidth, true);
});
await check("a note can open each of its transcript sources", async () => {
  // The summary's lines: its item, then Decisions, then Action items, each after a blank line and a heading.
  const summary = ".summary-view .cm-line:first-child";
  same(await app.count(`${summary} .note-source`), 2);
  same(await app.count(".summary-view .cm-line:last-child .note-source"), 0);
  await app.press(`${summary} .note-cite:first-child .note-source`);
  await app.shows("pilot program", ".line[data-active='true']");
  await app.press(`${summary} .note-cite:last-child .note-source`);
  await app.shows("kickoff", ".line[data-active='true']");
  same(await app.count(".play[data-playing='true']"), 0);
  // From the Speakers panel, a source brings the transcript back at its line.
  await app.press("#panel-transcript .panel-tab", "Speakers");
  await app.press(`${summary} .note-cite:first-child .note-source`);
  same(await app.evaluate(`!document.querySelector("#panel-transcript").hidden`), true);
  await app.shows("pilot program", ".line[data-active='true']");
  same(await app.evaluate(`(() => {
    const row = document.querySelector(".line[data-active='true']").getBoundingClientRect();
    const view = document.querySelector(".transcript").getBoundingClientRect();
    return row.top < view.bottom && row.bottom > view.top;
  })()`), true);
});
await check("an audio file imports through the file dialog", async () => {
  await app.press("[aria-label='Import']");
  await choose(app.pid, "Import an audio file", file("Warehouse memo.wav"));
  await app.shows("Warehouse memo", ".library", 60);
  await idle();
  // The meeting being read stays open.
  await app.shows("Budget review", "h1");
  await app.press(".meeting", "Warehouse memo");
  await app.shows("Warehouse memo", "h1");
  await app.shows("cardboard", ".transcript");
});
await check("Ollama writes notes automatically after import", async () => {
  await app.shows("Warehouse inventory reviewed.", ".written");
  same(notesRequests.length, 4);
});

await check("a line that cannot play says why and gives its button back", async () => {
  await app.press(".play");
  await app.shows("nothing plays while files replace", ".banner.problem");
  same(await app.count(".play[data-playing='true']"), 0);
  await app.press(".banner.problem .btn", "Dismiss");
});
await check("search finds a quote and opens its line", async () => {
  await app.type("[aria-label='Search meetings']", "pilot prog");
  await until("one result", async () => (await app.count(".meeting")) === 1);
  same(await app.evaluate(`document.querySelector(".snippet mark")?.innerText`), "pilot");
  await app.press(".meeting", "Budget review");
  await app.shows("Budget review", "h1");
  // The transcript opens on the match bar, with its expandable match list.
  await app.shows("pilot prog", ".findbar");
  await app.press(".findbar .btn", "List");
  await app.shows("pilot program", ".match-list .hits");
  await app.shows("The team reviewed the launch budget.", ".written");
  await until("the line", () => app.evaluate(`document.querySelector(".line[data-active='true']")?.innerText.includes("pilot program")`));
  await app.shot(file("search.png"));
});
await check("a search jumps to its line in the meeting already open", async () => {
  await app.type("[aria-label='Search meetings']", "kickoff");
  await until("the line", () => app.evaluate(`document.querySelector(".line[data-active='true']")?.innerText.includes("kickoff")`));
});
await check("several matches can be stepped through", async () => {
  await app.type("[aria-label='Search meetings']", "budget");
  await app.shows("1 of 2", ".findbar");
  await app.press("[aria-label='Next match']");
  await app.shows("2 of 2", ".findbar");
});
await check("search finds titles and says when nothing matches", async () => {
  await app.type("[aria-label='Search meetings']", "warehouse");
  await app.shows("Warehouse memo", ".meeting-list");
  await app.type("[aria-label='Search meetings']", "zebra");
  await app.shows("No meetings match", ".library");
});
await check("the UI SDK bridge searches and opens the best match", async () => {
  await app.type("[aria-label='Search meetings']", "cardboard");
  await app.press(".agent-card .demo-button");
  await app.shows("Opened Warehouse memo", ".agent-card");
  await app.shows("Warehouse memo", "h1");
  await app.press("[aria-label='Clear search']");
  await until("the whole library", async () => (await app.count(".meeting")) === 2);
});

await check("settings record a new shortcut and refuse a bare key", async () => {
  await openSettings("Shortcuts");
  await app.shot(file("settings.png"));
  await app.press("[aria-label='Change recording shortcut']");
  await app.shows("Press new shortcut", ".settings");
  await app.key("a", { code: "KeyA", keyCode: 65 });
  await app.shows("Hold Ctrl, Alt", ".settings");
  await app.key("F10", { modifiers: 1 | 2 | 8 });
  await app.shows("Ctrl+Alt+Shift+F10", ".settings kbd");
  same(settings().hotkey, "Ctrl+Alt+Shift+F10");
  // Changing a shortcut preserves the theme and notes preferences.
  same(settings().theme, "dark");
  same([settings().notes, settings().ollama_model], ["ollama", "test-notes"]);
});
await check("Escape cancels a shortcut without closing the settings", async () => {
  await app.press("[aria-label='Change pause shortcut']");
  await app.shows("Press new shortcut", ".settings");
  await app.key("Escape");
  await until("the shortcut to be kept", async () => !(await app.has("Press new shortcut", ".settings")));
  same(await app.count(".settings kbd"), 2);
});
await check("the export folder can be turned off", async () => {
  await app.press(".dnav button", "Storage");
  await app.press(".settings .btn", "Turn off");
  await until("the setting", () => settings().export_folder === null);
  await closeSettings();
});
await check("reading and appearance preferences restyle the preview and the transcript", async () => {
  await openSettings("Appearance");
  await pickTheme("Light");
  await app.press(".dnav button", "Reading");
  for (const [group, option] of [["Font", "Atkinson"], ["Text size", "20 px"], ["Line spacing", "Loose"], ["Line width", "Wide"]]) {
    await pickReading(group, option);
  }
  const wide = await readingLooks();
  await pickReading("Line width", "Narrow");
  const narrowLook = await readingLooks();
  same(narrowLook.theme, ["light", "rgb(255, 255, 255)", "#f6f6f6"]);
  same(narrowLook.vars, ["20px", "2", "50ch"]);
  // Both the Settings preview and the transcript behind it follow the choices.
  for (const text of [narrowLook.preview, narrowLook.line]) same([text.size, text.leading, text.atkinson], ["20px", "40px", true]);
  // Narrow is 50 characters, Wide 78.
  const ratio = wide.line.measure / narrowLook.line.measure;
  if (ratio < 1.5 || ratio > 1.62) throw new Error(`wide/narrow measure ${ratio}`);
  await closeSettings();
});

await check("closing the window hides it and the app goes on", async () => {
  same(windowShown(app.pid), true);
  powershell(`${win32} [void][W]::PostMessage([W]::Find(${app.pid}, '', 'Monday', $true), 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)`);
  await until("the window to hide", () => !windowShown(app.pid));
  same(app.exited(), undefined);
});
await check("the new global shortcut records with the window hidden", async () => {
  const started = (app.logText().match(/RecordingStarted/g) ?? []).length;
  chord(0x79); // F10
  await until("the recording", () => (app.logText().match(/RecordingStarted/g) ?? []).length === started + 1);
  chord(0x78); // F9
  await until("the pause", () => /RecordingPaused \{ meeting: MeetingId\(3\)/.test(app.logText()));
  chord(0x78);
  await until("the resume", () => /RecordingResumed \{ meeting: MeetingId\(3\)/.test(app.logText()));
});
await check("a click on the tray icon brings the window back", async () => {
  powershell(`${win32} [void][W]::PostMessage([W]::Find(${app.pid}, 'tray_icon_app', '', $false), 6002, [IntPtr]::Zero, [IntPtr]0x202)`);
  await until("the window", () => windowShown(app.pid));
  await app.shows("Recording", ".recstrip");
});
await check("a past meeting can be read while recording", async () => {
  await app.press(".meeting", "Budget review");
  await app.shows("Budget review", "h1");
  // Away from the live meeting, the strip stays in reach with Stop and Open meeting.
  await app.shows("Stop", ".recstrip");
  await app.shows("Open meeting", ".recstrip");
  await app.press(".live-link");
  await app.shows("Recording", ".livepanel");
  same(await onScreen(".recstrip .btn.ghost"), false);
});
await check("a search keeps the live recording in reach", async () => {
  await app.type("[aria-label='Search meetings']", "budget");
  same(await onScreen(".live-link"), true);
  await app.press("[aria-label='Clear search']");
});
await check("a second copy on the same meetings is refused", async () => {
  const second = spawn(options.exe, [], { stdio: "ignore", env: { ...process.env, MONDAY_DATA_DIR: data, WEBVIEW2_USER_DATA_FOLDER: file("webview2") } });
  let code;
  second.on("exit", (exit) => { code = exit; });
  await until("the message", () => powershell(`${win32}
    $d = [W]::Find(${second.pid}, '', 'Monday could not start', $true)
    if ($d -ne [IntPtr]::Zero) { [void][W]::PostMessage($d, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero); 'yes' }`) === "yes", 20);
  await until("its exit", () => code !== undefined);
  same(code, 1);
});

await check("a crash keeps the recording, which can be finalised", async () => {
  await app.shows("launch budget", ".transcript", 40);
  app.close();
  app.kill();
  await until("the crash", () => app.exited());
  app = await launch(run);
  await app.shows("Interrupted", ".library");
  await app.shows("launch budget", ".transcript");
  // The page must show the work, not the old offer to finalise.
  await app.evaluate(`new MutationObserver(() => {
    if (document.querySelector(".proc") && !document.querySelector(".callout")) window.sawProcessing = true;
  }).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true })`);
  await app.press(".callout .btn", "Finalise");
  await idle();
  same(await app.evaluate("window.sawProcessing"), true);
  await until("the meeting", async () => !(await app.has("Interrupted")));
});
await check("reading and appearance preferences survive a restart", async () => {
  const look = await readingLooks();
  same([look.theme[0], look.vars, look.line.size, look.line.atkinson], ["light", ["20px", "2", "50ch"], "20px", true]);
  // Back to the defaults for the checks that follow.
  await openSettings("Appearance");
  await pickTheme("Match system");
  await app.press(".dnav button", "Reading");
  for (const [group, option] of [["Font", "Inter"], ["Text size", "16 px"], ["Line spacing", "Relaxed"], ["Line width", "Medium"]]) {
    await pickReading(group, option);
  }
  same((await readingLooks()).vars, ["16px", "1.75", "64ch"]);
  await closeSettings();
});
await check("a meeting is deleted only after asking", async () => {
  await app.press("[aria-label='Meeting actions']");
  await app.press("[role='menuitem']", "Delete");
  await app.shows("cannot be undone", ".dialog.small");
  await app.shot(file("delete.png"));
  await app.press(".dialog.small .btn", "Cancel");
  await closedDialog();
  same(await app.count(".meeting"), 3);
  await app.press("[aria-label='Meeting actions']");
  await app.press("[role='menuitem']", "Delete");
  await app.press(".dialog.small .danger", "Delete meeting");
  await until("the meeting to go", async () => (await app.count(".meeting")) === 2);
  same(fs.existsSync(path.join(data, "audio/3")), false);
  await app.shows("Budget review", "h1");
});
await check("the layout holds in a narrow window", () => narrow(async () => {
  // The note fills the window; the list is a drawer, and transcript opens as a right drawer.
  same(await onScreen(".library"), false);
  same(await onScreen("#panel-transcript"), false);
  await app.shows("The pilot starts Monday.", ".written");
  same(await app.evaluate("document.documentElement.scrollWidth <= document.documentElement.clientWidth"), true);
  await app.shot(file("narrow.png"));
  await app.press(".summary-view .cm-line:nth-child(4) .note-source");
  await app.shows("pilot program", ".line[data-active='true']");
  same(await app.evaluate(`(() => {
    const row = document.activeElement;
    const target = row.getBoundingClientRect();
    const transcript = document.querySelector(".transcript").getBoundingClientRect();
    return document.querySelector(".main-col").inert &&
      row.matches(".line[data-active='true']") &&
      target.top < transcript.bottom && target.bottom > transcript.top;
  })()`), true);
  await app.press("[aria-label='Close Transcript']");
}));
await check("a narrow window keeps banners and the search shortcut with the list", () => narrow(async () => {
  await app.evaluate(`navigator.clipboard.writeText = async (text) => { window.copied = text; }`);
  await app.press("[aria-label='Meeting actions']");
  await app.press("[role='menuitem']", "Copy as Markdown");
  await app.shows("Copied as Markdown.", ".banners");
  await app.press(".mainbar [aria-label='Show Meetings']");
  await until("the drawer", () => onScreen(".library"));
  same(await onScreen(".banner"), true);
  await app.press(".meeting", "Budget review");
  await until("the drawer to close", async () => !(await onScreen(".library")));
  await ctrlK();
  await until("the drawer from Ctrl+K", () => onScreen(".library"));
  same(await searchFocused(), true);
  await app.press("[aria-label='Close Meetings']");
}));
await check("a narrow window keeps the recording controls across drawers", () => narrow(async () => {
  await app.press(".mainbar [aria-label='Record']");
  await app.shows("Recording", ".recstrip");
  await app.press(".mainbar [aria-label='Show Meetings']");
  await until("the drawer", () => onScreen(".library"));
  await app.shows("Stop", ".recstrip");
  await app.press(".recstrip button", "Stop");
  await until("the recording to stop", async () => !(await onScreen(".recstrip")));
  await idle();
}));
await check("quitting from the tray while recording keeps the meeting", async () => {
  await app.press(".mainbar [aria-label='Record']");
  await app.shows("Recording", ".recstrip");
  await sleep(1500);
  // Opens the tray menu, then sends its keys to the menu's own window.
  powershell(`${win32}
    $t = [W]::Find(${app.pid}, 'tray_icon_app', '', $false)
    [void][W]::PostMessage($t, 6002, [IntPtr]::Zero, [IntPtr]0x205)
    Start-Sleep -Milliseconds 900
    foreach ($key in 0x26, 0x0D) { [void][W]::PostMessage($t, 0x0100, [IntPtr]$key, [IntPtr]::Zero); Start-Sleep -Milliseconds 200 }`);
  await until("the exit", () => app.exited(), 20);
  same(app.exited().code, 0);
  if (!app.logText().includes("engine thread joined")) throw new Error("the engine was not joined");
});
await check("no errors reached the console", () => same(app.consoleErrors, []));

app.close();
if (!app.exited()) app.kill();
ollama.close();
console.log(`log: ${app.log}\n${failures} failure(s)`);
process.exit(failures ? 1 : 0);
