// Takes the screenshots for the README and docs from the real App, run against
// the shell check's demo library. No devices, models or personal data.
// The clock, time zone and locale are fixed, so a rerun gives the same images
// until the UI changes.
//
//   node scripts/screenshots.mjs [folder]     (default: ../../target/screenshots)
//
// `just screenshots-publish` puts them on the `media` branch, which the docs link to.
import fs from "node:fs";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "../verify/browser.mjs";

const root = path.resolve(import.meta.dirname, "..");
const out = path.resolve(process.argv[2] ?? path.join(root, "../../target/screenshots"));

// The data is the shell check's, with notes set up as they would be in use.
const shell = fs.readFileSync(path.join(root, "verify/shell-ui.mjs"), "utf8");
const start = shell.indexOf("const mockApi = `") + "const mockApi = `".length;
const mockApi = shell.slice(start, shell.indexOf("\n`;\n", start));
const swap = (text, from, to) => {
  if (!text.includes(from)) throw new Error(`The shell check's data changed: no "${from}"`);
  return text.replace(from, to);
};
const desktopApi = swap(swap(swap(mockApi, "Next *steps*", "Next steps"), "notes: { language: null, ollamaUrl: null",
  "notes: { language: { runsOn: 'ollama', model: 'qwen3:8b', thinking: null }, ollamaUrl: 'http://localhost:11434'"),
  "template: 'default', templates: []", "template: 'default', templates: [{ id: 'default', name: 'Default' }]");
const phoneApi = swap(desktopApi, "mobile: false", "mobile: true");

// A Thursday afternoon, so the library and calendar look lived in.
const now = new Date("2026-03-12T16:30:00Z");

const server = await createServer({ root, configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  fs.mkdirSync(out, { recursive: true });
  const errors = [];

  const open = async ({ api, ...options }) => {
    const context = await browser.newContext({ locale: "en-US", timezoneId: "UTC", ...options });
    await context.clock.setFixedTime(now);
    const page = await context.newPage();
    page.on("pageerror", (error) => errors.push(error.message));
    await page.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: api }));
    await page.goto(server.resolvedUrls.local[0]);
    await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
    return page;
  };
  const shot = async (page, name) => {
    await page.mouse.move(0, 0);
    await page.screenshot({ path: path.join(out, `${name}.png`), animations: "disabled" });
    console.log(`  ${name}.png`);
  };
  const mode = (page, name) => page.getByRole("tab", { name, exact: true }).click();

  console.log(`Saving to ${out}`);
  const desk = await open({ api: desktopApi, viewport: { width: 1280, height: 800 }, colorScheme: "light" });
  await desk.getByRole("complementary", { name: "Transcript" }).waitFor();
  await shot(desk, "meeting-light");

  await mode(desk, "Dictation");
  await desk.getByRole("complementary", { name: "Recent dictations" }).waitFor();
  await shot(desk, "dictation");

  await mode(desk, "Calendar");
  await desk.getByText("Beta check-in").first().waitFor();
  await shot(desk, "calendar");

  await mode(desk, "Meetings");
  await desk.getByRole("button", { name: "New meeting" }).click();
  await desk.getByRole("textbox", { name: "Title of the next meeting" }).fill("Beta planning");
  await desk.getByRole("button", { name: "Start recording", exact: true }).first().click();
  await desk.getByRole("group", { name: "Recording controls" }).waitFor();
  await shot(desk, "recording");

  const dark = await open({ api: desktopApi, viewport: { width: 1280, height: 800 }, colorScheme: "dark" });
  await dark.getByRole("complementary", { name: "Transcript" }).waitFor();
  await shot(dark, "meeting-dark");

  const phone = await open({ api: phoneApi, viewport: { width: 390, height: 820 }, hasTouch: true, isMobile: true, colorScheme: "dark" });
  await shot(phone, "phone");

  if (errors.length) throw new Error(`The page reported errors:\n${errors.join("\n")}`);
} finally {
  await browser?.close();
  await server.close();
}
