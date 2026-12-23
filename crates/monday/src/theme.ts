/**
 * Appearance preferences, and putting them on the page: light or dark, a
 * theme for each, an accent colour and CSS snippets on top of it, and speaker-name
 * colours. `themes.ts` has the themes to choose from.
 */
import type { UserCss } from "./bindings";
import { DEFAULT_THEME, allThemes, themeVars, type Theme, type ThemeScheme } from "./themes";

export type AppearanceMode = "system" | "light" | "dark";

export type AppearancePrefs = {
  mode: AppearanceMode;
  /** The light theme's name. It is kept while the theme's files are missing. */
  lightTheme: string;
  /** The dark theme's name. It is kept while the theme's files are missing. */
  darkTheme: string;
  /** The names of Monday's themes that the person added to their list. */
  added: readonly string[];
  /** The person's own accent colour, as `#rrggbb`. `null` is the theme's. */
  accent: string | null;
  /** The names of the snippets that are on. */
  snippets: readonly string[];
  /** Colours speaker names in transcripts, note citations, and the Speakers panel. */
  colourSpeakerNames: boolean;
};

/** Monday's own look, with nothing of the person's on top. */
export const ownLook = {
  lightTheme: DEFAULT_THEME,
  darkTheme: DEFAULT_THEME,
  accent: null,
  snippets: [],
} satisfies Partial<AppearancePrefs>;

/** The preference that holds each scheme's theme. */
export const themeKey = { light: "lightTheme", dark: "darkTheme" } as const satisfies Record<ThemeScheme, keyof AppearancePrefs>;

const defaults: AppearancePrefs = { mode: "system", ...ownLook, added: [], colourSpeakerNames: true };

const STORAGE_KEY = "monday.appearance.v3";
const LEGACY_V2_KEY = "monday.appearance.v2";
const LEGACY_V1_KEY = "monday.appearance.v1";
const LEGACY_READING_KEY = "monday.reading.v1";

function parseMode(value: unknown): AppearanceMode | null {
  return value === "light" || value === "dark" || value === "system" ? value : null;
}

function readObject(key: string): Record<string, unknown> {
  try {
    const value: unknown = JSON.parse(window.localStorage.getItem(key) ?? "null");
    return value && typeof value === "object" ? value as Record<string, unknown> : {};
  } catch {
    return {};
  }
}

/** Extracts valid appearance preferences from an untrusted object (such as an imported file). */
export function parseAppearancePrefs(saved: Record<string, unknown>): Partial<AppearancePrefs> {
  const patch: Partial<AppearancePrefs> = {};
  const mode = parseMode(saved.mode);
  if (mode !== null) patch.mode = mode;
  const name = (value: unknown) => typeof value === "string" && value.trim() !== "" ? value : undefined;
  // Older files have one `theme` for both schemes.
  const both = name(saved.theme);
  const lightTheme = name(saved.lightTheme) ?? both;
  const darkTheme = name(saved.darkTheme) ?? both;
  if (lightTheme !== undefined) patch.lightTheme = lightTheme;
  if (darkTheme !== undefined) patch.darkTheme = darkTheme;
  if (Array.isArray(saved.added)) {
    patch.added = saved.added.filter((name): name is string => typeof name === "string");
  }
  if (saved.accent === null || (typeof saved.accent === "string" && /^#[0-9a-f]{6}$/i.test(saved.accent))) {
    patch.accent = saved.accent;
  }
  if (Array.isArray(saved.snippets)) {
    patch.snippets = saved.snippets.filter((name): name is string => typeof name === "string");
  }
  if (typeof saved.colourSpeakerNames === "boolean") {
    patch.colourSpeakerNames = saved.colourSpeakerNames;
  }
  return patch;
}

/** Loads the preferences. What is missing or broken gets its default. Older versions only give their mode. */
export function loadAppearancePrefs(): AppearancePrefs {
  const saved = readObject(STORAGE_KEY);
  const parsed = parseAppearancePrefs(saved);
  return {
    ...defaults,
    ...parsed,
    mode: parsed.mode
      ?? parseMode(readObject(LEGACY_V2_KEY).mode)
      ?? parseMode(readObject(LEGACY_V1_KEY).mode)
      ?? parseMode(readObject(LEGACY_READING_KEY).theme)
      ?? defaults.mode,
  };
}

export function saveAppearancePrefs(prefs: AppearancePrefs): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
    window.localStorage.removeItem(LEGACY_V2_KEY);
    window.localStorage.removeItem(LEGACY_V1_KEY);
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

export function resolveActiveScheme(prefs: AppearancePrefs): ThemeScheme {
  if (prefs.mode !== "system") return prefs.mode;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

/** Default and the person's own themes are always in their list. */
export const alwaysListed = (theme: Theme) => theme.yours || theme.name === DEFAULT_THEME;

/** Whether Settings offers the theme. The others are only in the theme browser. */
export const isListed = (theme: Theme, added: readonly string[]) => alwaysListed(theme) || added.includes(theme.name);

/** The CSS of the theme chosen for a scheme, or why Monday shows Default instead. */
export type ChosenTheme = { css: string } | { problem: "missing" | "empty" | "noScheme" };

export function chosenTheme(prefs: AppearancePrefs, scheme: ThemeScheme, user: UserCss | null): ChosenTheme {
  const theme = allThemes(user).find(({ name }) => name === prefs[themeKey[scheme]]);
  if (!theme) return { problem: "missing" };
  if (theme.css.trim() === "") return { problem: "empty" };
  if (!themeVars(theme.css)[scheme]) return { problem: "noScheme" };
  return { css: theme.css };
}

// Adopted sheets come after Monday's own, so a theme beats Monday and a
// snippet beats a theme. They also ignore `@import`, so a theme is one file.
// Each file has its own sheet, so a mistake in one ends where the file does.
let ownSheets: readonly CSSStyleSheet[] = [];

function adopt(files: readonly string[]): void {
  const sheets = files.map((css) => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    return sheet;
  });
  document.adoptedStyleSheets = [...document.adoptedStyleSheets.filter((sheet) => !ownSheets.includes(sheet)), ...sheets];
  ownSheets = sheets;
}

/** Shows the preferences on the page. `user` is `null` until the person's files are read. */
export function applyAppearance(prefs: AppearancePrefs, scheme: ThemeScheme, user: UserCss | null): void {
  const root = document.documentElement;
  const { body } = document;
  root.dataset.theme = scheme;
  root.dataset.colourSpeakerNames = String(prefs.colourSpeakerNames);
  root.style.colorScheme = scheme;
  // The names a theme's own CSS uses.
  body.classList.toggle("theme-light", scheme === "light");
  body.classList.toggle("theme-dark", scheme === "dark");
  const theme = chosenTheme(prefs, scheme, user);
  const snippets = (user?.snippets ?? []).filter(({ name }) => prefs.snippets.includes(name));
  adopt(["css" in theme ? theme.css : "", ...snippets.map(({ css }) => css)]);
  for (const [name, value] of Object.entries(accentVars(prefs.accent))) body.style.setProperty(name, value);
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) meta.content = shownColour("--background-secondary");
}

/** What the person's accent colour changes. Empty values give each variable back to the theme. */
function accentVars(accent: string | null): Record<string, string> {
  const channels = [1, 3, 5].map((at) => parseInt((accent ?? "#000000").slice(at, at + 2), 16));
  // Black reads better than white on anything lighter than this.
  const light = luminance(channels) > 0.179;
  const use = (value: string) => accent === null ? "" : value;
  return {
    "--interactive-accent": accent ?? "",
    "--interactive-accent-hover": use(`color-mix(in srgb, ${accent} 88%, ${light ? "white" : "black"})`),
    "--text-on-accent": use(light ? "#000000" : "#ffffff"),
    "--text-accent": use(`color-mix(in srgb, ${accent} 55%, var(--text-normal))`),
    "--background-modifier-active-hover": use(`color-mix(in srgb, ${accent} 18%, var(--background-primary))`),
  };
}

/** WCAG relative luminance of 8-bit sRGB channels. */
function luminance(channels: readonly number[]): number {
  const [r = 0, g = 0, b = 0] = channels.map((channel) => {
    const part = channel / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** A colour variable as the page has it now, as 8-bit sRGB, whatever CSS it is written in. */
function shownChannels(variable: string): readonly number[] {
  const probe = document.createElement("i");
  probe.style.color = `var(${variable})`;
  document.body.append(probe);
  const { color } = getComputedStyle(probe);
  probe.remove();
  const context = new OffscreenCanvas(1, 1).getContext("2d");
  if (!context) return [0, 0, 0];
  context.fillStyle = color;
  context.fillRect(0, 0, 1, 1);
  return [...context.getImageData(0, 0, 1, 1).data.slice(0, 3)];
}

/** A colour variable as the page has it now, as `#rrggbb`. */
export function shownColour(variable: string): string {
  return `#${shownChannels(variable).map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
}

const readable = [["--text-normal", "main text"], ["--text-muted", "quiet text"], ["--text-accent", "links"]] as const;

/** The kinds of text that fall under WCAG AA on the page as it looks now. */
export function faintText(): readonly string[] {
  const surfaces = ["--background-primary", "--background-secondary"].map((name) => luminance(shownChannels(name)));
  return readable.filter(([name]) => {
    const ink = luminance(shownChannels(name));
    return surfaces.some((surface) => (Math.max(ink, surface) + 0.05) / (Math.min(ink, surface) + 0.05) < 4.5);
  }).map(([, label]) => label);
}
