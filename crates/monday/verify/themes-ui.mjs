// Verifies themes: the ones that come with Monday, the person's own files,
// CSS snippets, the accent colour, and the way back from CSS that hides things.
// `--shots <folder>` also saves pictures.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { createServer } from "vite";
import { launchBrowser } from "./browser.mjs";

// The rest of the app's data is the design language check's.
const ledger = fs.readFileSync(path.join(import.meta.dirname, "ledger-ui.mjs"), "utf8");
const mockApi = ledger.slice(ledger.indexOf("const mockApi = `") + 17, ledger.indexOf("\n`;\n"))
  .replace("userCss: async () => ({ themes: [], snippets: [] }),", `
  userCss: async () => structuredClone(window.files),
  copyTheme: async (from, css) => {
    const name = 'My ' + from;
    window.files.themes.push({ name, author: null, css });
    return name;
  },
  openCssFolder: async (folder) => { window.opened = folder; },`)
  + "\nwindow.files ??= { themes: [], snippets: [] };\nwindow.emit = (name) => { for (const h of listeners.get(name) ?? []) h(null); };\n";

const shots = process.argv.includes("--shots") ? process.argv[process.argv.indexOf("--shots") + 1] : null;
const shot = (page, name) => shots && page.screenshot({ path: path.join(shots, `${name}.png`) });

const server = await createServer({ root: path.resolve(import.meta.dirname, ".."), configFile: false, logLevel: "error", server: { host: "127.0.0.1", port: 0 } });
let browser;
try {
  await server.listen();
  browser = await launchBrowser();
  const errors = [];
  const open = async (viewport, files) => {
    const page = await browser.newPage({ viewport });
    page.on("pageerror", (error) => errors.push(error.message));
    if (files) await page.addInitScript((given) => { window.files = given; }, files);
    await page.route("**/src/api.ts", (route) => route.fulfill({ contentType: "application/javascript", body: mockApi }));
    await page.goto(server.resolvedUrls.local[0]);
    await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
    return page;
  };
  const paper = (page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const openAppearance = async (page) => {
    await page.keyboard.press("Control+,");
    await page.getByRole("heading", { name: "Appearance", exact: true }).waitFor();
  };

  const page = await open({ width: 1280, height: 860 });
  await openAppearance(page);
  const lightTheme = page.getByRole("combobox", { name: "Light theme", exact: true });
  const theme = page.getByRole("combobox", { name: "Dark theme", exact: true });
  const picker = { Light: lightTheme, Dark: theme };
  const note = page.locator(".theme-note");
  const scheme = (name) => page.getByRole("group", { name: "Light or dark" }).getByRole("button", { name }).click();

  // Every built-in theme keeps WCAG AA for text, and 3:1 for control borders, in each scheme it has.
  // Only Default is in the list at first. The browser adds the others, one click each.
  const listed = () => theme.getByRole("option").allInnerTexts();
  assert.deepEqual(await listed(), ["Default"]);
  await page.getByRole("button", { name: "Browse" }).click();
  const browse = page.getByRole("dialog", { name: "Themes" });
  const names = await browse.locator(".theme-card strong").allInnerTexts();
  assert.deepEqual(names, [
    "Default", "Paper", "Sage", "Sepia", "High contrast", "Typewriter", "Border", "Carbon",
    "Catppuccin", "Coffee", "Crimson", "Dracula", "Everforest", "Expresso", "Forest", "Gruvbox",
    "Harbor", "Horizon", "Mocha Dark", "Mulberry", "Neutral", "Nightfox", "Nord", "Nordic",
    "Panda Syntax", "Parchment", "Rosé Pine", "Sonokai Espresso", "Tokyo Night",
  ]);
  // Each card says which modes the theme has, together on the left.
  const modes = (name) => browse.locator(`.theme-card:has([data-theme-name="${name}"]) .theme-modes small`).allInnerTexts();
  assert.deepEqual(await modes("Nord"), ["Dark", "Light"]);
  assert.deepEqual(await modes("Dracula"), ["Dark"]);
  for (const name of names.slice(1)) await browse.getByRole("button", { name: `Add ${name} to list`, exact: true }).click();
  await page.keyboard.press("Escape");
  assert.deepEqual(await listed(), names);
  // The light list leaves out themes with no light version.
  const darkOnly = ["Coffee", "Dracula", "Horizon", "Mocha Dark", "Nordic", "Tokyo Night"];
  assert.deepEqual(await lightTheme.getByRole("option").allInnerTexts(), names.filter((name) => !darkOnly.includes(name)));
  const looks = new Map(names.map((name) => [name, ""]));
  for (const mode of ["Light", "Dark"]) {
    await scheme(mode);
    for (const name of names) {
      if (darkOnly.includes(name) && mode === "Light") continue;
      await picker[mode].selectOption(name);
      assert.equal(await note.count(), 0, `${name} ${mode} has no note`);
      const { look, weak } = await page.evaluate(() => {
        const context = new OffscreenCanvas(1, 1).getContext("2d");
        const light = (variable) => {
          const probe = document.body.appendChild(document.createElement("i"));
          probe.style.color = `var(${variable})`;
          context.fillStyle = getComputedStyle(probe).color;
          probe.remove();
          // What can be seen through, such as a search match, lies on the side panel.
          const shown = context.fillStyle;
          context.fillStyle = getComputedStyle(document.body).getPropertyValue("--background-secondary");
          context.fillRect(0, 0, 1, 1);
          context.fillStyle = shown;
          context.fillRect(0, 0, 1, 1);
          const [r, g, b] = [...context.getImageData(0, 0, 1, 1).data].map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        const ratio = (one, two) => {
          const [high, low] = [light(one), light(two)].sort((a, b) => b - a);
          return (high + 0.05) / (low + 0.05);
        };
        // Page, side panel, chosen row, and what is under the pointer. A hovered line is between the last and the side.
        const pages = ["--bg2", "--side", "--acs", "--sunk"];
        const speakers = ["--sp0", "--sp1", "--sp2", "--sp3", "--sp4", "--sp5"];
        const pairs = [
          ...["--t", "--t2", "--ac", "--rec", "--wait", "--ok", ...speakers]
            .flatMap((ink) => pages.map((surface) => [ink, surface, 4.5])),
          ...["--t", "--t2", "--ac", ...speakers].map((ink) => [ink, "--hl-row", 4.5]),
          // Badges, on a tint of their own colour.
          ["--rec", "--rec-soft", 4.5], ["--warn", "--warn-soft", 4.5],
          ...[1, 2, 3, 4, 5, 6].map((n) => [`--s${n}`, `--s${n}-bg`, 4.5]),
          ["--aci", "--ac", 4.5], ["--reci", "--rec", 4.5],
          ["--text-on-accent", "--btn-primary", 4.5], ["--text-on-accent", "--btn-primary-hover", 4.5],
          ...["--ctl", "--unk"].flatMap((line) => pages.slice(0, 2).map((surface) => [line, surface, 3])),
        ];
        return {
          look: ["--bg2", "--side", "--btn-primary", "--sp0", "--sp3"].map((name) => getComputedStyle(document.body).getPropertyValue(name)).join(),
          weak: pairs.map(([ink, surface, least]) => ({ ink, surface, least, has: ratio(ink, surface) }))
            .filter(({ has, least }) => has < least).map(({ ink, surface, has }) => `${ink} on ${surface}: ${has.toFixed(2)}`),
        };
      });
      assert.deepEqual(weak, [], `${name} ${mode} is readable`);
      looks.set(name, looks.get(name) + look);
    }
  }
  // Two themes may share a scheme, such as the light one of Expresso and Sonokai Espresso, but not both.
  assert.equal(new Set(looks.values()).size, names.length, "Every theme looks different");

  // A theme may change the interface's font, and never the reading font.
  const fonts = () => page.evaluate(() => [".mh-sub", ".line-txt"].map((s) => getComputedStyle(document.querySelector(s)).fontFamily.includes("Courier")));
  await theme.selectOption("Typewriter");
  assert.deepEqual(await fonts(), [true, false]);
  await theme.selectOption("Default");
  assert.deepEqual(await fonts(), [false, false]);

  // The browser: search, a theme's page, use it, and back one step at a time.
  await shot(page, "appearance");
  await page.getByRole("button", { name: "Browse" }).click();
  await browse.getByRole("button", { name: "Remove Nord from list" }).click();
  await browse.getByRole("button", { name: "Remove Dracula from list" }).click();
  await browse.getByRole("button", { name: "Add Nord to list" }).waitFor();
  assert.equal(await browse.getByRole("button", { name: "Default is always in your list" }).count(), 0, "Default is in use");
  await shot(page, "browse");
  await browse.getByRole("searchbox", { name: "Search themes" }).fill("dayfox");
  assert.deepEqual(await browse.locator(".theme-card strong").allInnerTexts(), ["Nightfox"], "Search reads the description too");
  await browse.getByRole("searchbox", { name: "Search themes" }).fill("nord");
  assert.deepEqual(await browse.locator(".theme-card strong").allInnerTexts(), ["Nord", "Nordic"]);
  await browse.getByRole("button", { name: /^Nord / }).click();
  const nord = page.getByRole("dialog", { name: "Nord" });
  await nord.getByRole("button", { name: "Add to list" }).click();
  await nord.getByRole("button", { name: "Remove from list" }).click();
  await nord.getByRole("button", { name: "Use this theme" }).click();
  assert.equal(await nord.getByRole("button", { name: /list/ }).count(), 0, "The theme in use stays in the list");
  assert.equal(await nord.getByRole("button", { name: "In use" }).isDisabled(), true);
  assert.equal(await paper(page), "rgb(46, 52, 64)");
  await shot(page, "theme");
  await page.keyboard.press("Escape");
  await browse.waitFor();
  // Back in the list, focus returns to the card on the next frame.
  await browse.getByRole("button", { name: /^Nord / }).and(page.locator(":focus")).waitFor({ timeout: 2000 });
  await page.keyboard.press("Escape");
  await browse.waitFor({ state: "detached" });
  assert.equal(await theme.inputValue(), "Nord");

  // Using a theme added it, and the list survives a restart.
  await theme.selectOption("Paper");
  await page.reload();
  await page.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  await openAppearance(page);
  assert.deepEqual(await listed(), names.filter((name) => name !== "Dracula"));

  // A copy becomes the person's own theme, in use, with its folder open.
  await page.getByRole("button", { name: "Browse" }).click();
  await browse.getByRole("button", { name: /^Paper/ }).click();
  await page.getByRole("button", { name: "Make a copy to edit" }).click();
  await page.getByRole("dialog", { name: "My Paper" }).waitFor();
  assert.equal(await page.evaluate(() => window.opened), "themes");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  assert.equal(await theme.inputValue(), "My Paper");

  // An edit in another app shows when the person comes back. So does a theme that went wrong.
  const edit = async (change) => {
    await page.evaluate(change);
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  };
  await edit(() => { window.files.themes[0].css = ".theme-dark { --background-primary: rgb(1, 2, 3); --text-muted: #222; }"; });
  await note.getByText("In this look, quiet text may be too faint to read easily.").waitFor();
  assert.equal(await paper(page), "rgb(1, 2, 3)");
  // The copy was both the light and the dark theme. Its light version is gone now.
  assert.equal(await lightTheme.inputValue(), "My Paper");
  await scheme("Light");
  await note.getByText("My Paper has no light version. Monday shows Default while you use light.").waitFor();
  assert.equal(await paper(page), "rgb(255, 255, 255)");
  await scheme("Dark");
  await edit(() => { window.files.themes[0].css = " "; });
  await note.getByText("My Paper has an empty theme.css. Monday shows Default until it is fixed.").waitFor();
  assert.equal(await paper(page), "rgb(30, 30, 30)");
  await edit(() => { window.files.themes = []; });
  await note.getByText("My Paper is not in your themes folder. Monday shows Default until it is back.").waitFor();
  assert.equal(await theme.inputValue(), "My Paper");
  await page.close();

  // The person's files: their theme replaces Monday's of that name, a snippet beats it, and both survive a restart.
  const files = {
    themes: [{ name: "Nord", author: "Ada", css: ".theme-light, .theme-dark { --background-primary: #102030; }" }],
    snippets: [{ name: "plain", css: "/* No ribbon */\n.ribbon { display: none; }" }, { name: "red", css: "/* Red page */ .theme-light, .theme-dark { --background-primary: rgb(90, 0, 0); }" }],
  };
  const own = await open({ width: 1280, height: 860 }, files);
  await openAppearance(own);
  for (const name of ["Light theme", "Dark theme"]) {
    const ownTheme = own.getByRole("combobox", { name, exact: true });
    assert.equal((await ownTheme.getByRole("option").allInnerTexts()).filter((option) => option === "Nord").length, 1);
    await ownTheme.selectOption("Nord");
  }
  assert.equal(await paper(own), "rgb(16, 32, 48)");
  await own.getByText("Red page", { exact: true }).waitFor();
  await own.getByRole("switch", { name: "red" }).click();
  assert.equal(await paper(own), "rgb(90, 0, 0)");
  await own.getByRole("button", { name: "Reload snippets" }).click();
  await own.getByText("2 snippets found.").waitFor();
  await own.getByRole("button", { name: "Open snippets folder" }).click();
  assert.equal(await own.evaluate(() => window.opened), "snippets");

  // A mistake in one snippet stays in that file: "broken" comes before "red" and never closes.
  await own.evaluate(() => {
    window.files.snippets.unshift({ name: "broken", css: ".nothing { color: red; /* " });
    window.dispatchEvent(new Event("focus"));
  });
  await own.getByRole("switch", { name: "broken" }).click();
  assert.equal(await paper(own), "rgb(90, 0, 0)");
  await own.getByRole("switch", { name: "broken" }).click();

  // The accent colour goes on top of the theme, with text on it that reads.
  const button = () => own.evaluate(() => {
    const el = document.body.appendChild(Object.assign(document.createElement("button"), { className: "btn primary" }));
    el.style.transition = "none";
    const { backgroundColor, color } = getComputedStyle(el);
    el.remove();
    return [backgroundColor, color];
  });
  await own.getByLabel("Accent colour").fill("#ffd000");
  assert.deepEqual(await button(), ["rgb(255, 208, 0)", "rgb(0, 0, 0)"]);
  await own.getByLabel("Accent colour").fill("#203080");
  assert.deepEqual(await button(), ["rgb(32, 48, 128)", "rgb(255, 255, 255)"]);
  await shot(own, "own");

  await own.reload();
  await own.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  await own.waitForFunction(() => getComputedStyle(document.body).backgroundColor === "rgb(90, 0, 0)");
  assert.deepEqual(await button(), ["rgb(32, 48, 128)", "rgb(255, 255, 255)"]);
  await openAppearance(own);
  await own.getByRole("button", { name: "Use the theme’s" }).click();
  assert.deepEqual((await button())[0], "rgb(113, 73, 203)");

  // The tray brings Monday's own look back when the person's CSS hides what they need.
  await own.getByRole("switch", { name: "plain" }).click();
  await own.keyboard.press("Escape");
  assert.equal(await own.locator(".ribbon").isVisible(), false);
  await own.evaluate(() => window.emit("reset-appearance"));
  await own.locator(".ribbon").waitFor();
  assert.equal(await paper(own), "rgb(255, 255, 255)");
  await own.close();

  // Themes written in other ways. Each has its schemes told apart, and its preview does not borrow from the theme in use.
  const ways = await open({ width: 1280, height: 860 }, {
    snippets: [],
    themes: [
      { name: "Grouped", author: null, css: ".theme-light { --background-primary: rgb(250, 250, 240); } @media screen { .theme-dark { --background-primary: rgb(9, 9, 9); } }" },
      { name: "On body", author: null, css: ".theme-dark { --text-normal: rgb(240, 240, 240); } body { --background-primary: rgb(20, 30, 40); --text-normal: rgb(1, 2, 3); }" },
      { name: "Only dark", author: null, css: ".theme-dark { --background-primary: rgb(8, 8, 8); } body { --font-interface: serif; }" },
    ],
  });
  await openAppearance(ways);
  const way = { Light: "Light theme", Dark: "Dark theme" };
  const wayPicker = (mode) => ways.getByRole("combobox", { name: way[mode], exact: true });
  const pick = (mode) => ways.getByRole("group", { name: "Light or dark" }).getByRole("button", { name: mode }).click();
  for (const [mode, name, colour] of [
    ["Light", "Grouped", "rgb(250, 250, 240)"], ["Dark", "Grouped", "rgb(9, 9, 9)"],
    ["Light", "On body", "rgb(20, 30, 40)"], ["Dark", "On body", "rgb(20, 30, 40)"],
    ["Dark", "Only dark", "rgb(8, 8, 8)"],
  ]) {
    await pick(mode);
    await wayPicker(mode).selectOption(name);
    assert.equal(await paper(ways), colour, `${name} in ${mode}`);
  }
  assert.equal((await wayPicker("Light").getByRole("option").allInnerTexts()).includes("Only dark"), false, "The light list has no dark-only theme");

  // The light and dark themes are separate choices.
  await wayPicker("Light").selectOption("Grouped");
  await pick("Light");
  assert.equal(await paper(ways), "rgb(250, 250, 240)");
  await pick("Dark");
  assert.equal(await paper(ways), "rgb(8, 8, 8)");
  await ways.getByRole("button", { name: "Browse" }).click();
  const wayBrowse = ways.getByRole("dialog", { name: "Themes" });
  await wayBrowse.getByRole("button", { name: /^Nord / }).click();
  await ways.getByRole("button", { name: "Use this theme" }).click();
  await ways.keyboard.press("Escape");
  const previewed = await wayBrowse.locator('.theme-card:has([data-theme-name="On body"]) .theme-mini').evaluate((el) => {
    const style = getComputedStyle(el);
    return ["--background-primary", "--text-normal", "--background-secondary"].map((name) => style.getPropertyValue(name));
  });
  assert.deepEqual(previewed, ["rgb(20, 30, 40)", "rgb(240, 240, 240)", "#262626"], "Its own colours, then Default's");

  // `monday reset-appearance` can also start the app. It resets once, and keeps the rest of the appearance.
  const saved = () => ways.evaluate(() => JSON.parse(localStorage.getItem("monday.appearance.v3")));
  assert.deepEqual([(await saved()).lightTheme, (await saved()).darkTheme], ["Nord", "Nord"], "Nord has both versions");
  await ways.goto(`${server.resolvedUrls.local[0]}?reset-appearance`);
  await ways.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  assert.equal(await paper(ways), "rgb(30, 30, 30)");
  const { mode, lightTheme: afterLight, darkTheme: afterDark, added } = await saved();
  assert.deepEqual([mode, afterLight, afterDark, added, new URL(ways.url()).search], ["dark", "Default", "Default", ["Nord"], ""]);

  // An older save has one theme for both schemes. It becomes both.
  await ways.evaluate(() => localStorage.setItem("monday.appearance.v3", JSON.stringify({ mode: "dark", theme: "Grouped" })));
  await ways.reload();
  await ways.getByRole("heading", { name: "Roadmap sync", exact: true }).waitFor();
  await ways.waitForFunction(() => getComputedStyle(document.body).backgroundColor === "rgb(9, 9, 9)");
  const migrated = await saved();
  assert.deepEqual([migrated.lightTheme, migrated.darkTheme, "theme" in migrated], ["Grouped", "Grouped", false]);
  await ways.close();

  // A phone has themes to pick, and neither files nor folders.
  const phone = await open({ width: 390, height: 844 });
  await phone.evaluate(() => window.ledgerTest.patch({ recording: { meeting: 1, recorded: 724000, paused: false, remind: false } }));
  await phone.keyboard.press("Control+,");
  await phone.getByRole("button", { name: "Appearance", exact: true }).click();
  await phone.getByRole("button", { name: "Open themes folder" }).waitFor();
  await phone.evaluate(async () => {
    const { api } = await import("/src/api.ts");
    const { settings } = await api.overview();
    window.ledgerTest.patch({ settings: { ...settings, mobile: true } });
  });
  await phone.getByRole("button", { name: "Open themes folder" }).waitFor({ state: "detached" });
  assert.equal(await phone.getByText("CSS snippets").count(), 0);
  await phone.getByRole("button", { name: "Browse" }).click();
  const phoneBrowse = phone.getByRole("dialog", { name: "Themes" });
  await phoneBrowse.getByRole("button", { name: "Stop" }).waitFor();
  assert.ok(await phone.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "No sideways scroll");
  await shot(phone, "phone-browse");
  await phoneBrowse.getByRole("button", { name: /^Sage/ }).click();
  await phone.getByRole("dialog", { name: "Sage" }).getByRole("button", { name: "Use this theme" }).click();
  assert.equal(await phone.getByRole("button", { name: "Make a copy to edit" }).count(), 0);
  assert.equal(await paper(phone), "rgb(250, 251, 247)");
  await shot(phone, "phone-theme");

  assert.deepEqual(errors, []);
  console.log("Themes UI passed: built-in themes and their contrast, the theme browser, the person's themes and snippets, accent colour, reset and phone.");
} finally {
  await browser?.close();
  await server.close();
}
