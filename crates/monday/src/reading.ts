/**
 * Reading preferences, stored locally in the webview.
 *
 * `readingOptions` is the one list of every choice: its stored value, its
 * label in Settings, and the CSS value it sets. Types, loading and the
 * Settings page all come from it.
 */
type ReadingOption<V extends string | number> = { value: V; label: string; css?: string };

const interStack = '"Inter Variable", system-ui, sans-serif';

export const readingOptions = {
  theme: [
    { value: "system", label: "System" },
    { value: "light", label: "Light" },
    { value: "dark", label: "Dark" },
  ],
  font: [
    { value: "inter", label: "Inter", css: interStack },
    { value: "atkinson", label: "Atkinson", css: `"Atkinson Hyperlegible", ${interStack}` },
    { value: "opendyslexic", label: "OpenDyslexic", css: `"OpenDyslexic", ${interStack}` },
  ],
  textSize: [
    { value: 14, label: "14 px", css: "14px" },
    { value: 16, label: "16 px", css: "16px" },
    { value: 18, label: "18 px", css: "18px" },
    { value: 20, label: "20 px", css: "20px" },
  ],
  lineSpacing: [
    { value: "compact", label: "Compact", css: "1.5" },
    { value: "relaxed", label: "Relaxed", css: "1.75" },
    { value: "loose", label: "Loose", css: "2" },
  ],
  lineWidth: [
    { value: "narrow", label: "Narrow", css: "50ch" },
    { value: "medium", label: "Medium", css: "64ch" },
    { value: "wide", label: "Wide", css: "78ch" },
  ],
} as const satisfies Record<string, readonly ReadingOption<string | number>[]>;

export type ReadingKey = keyof typeof readingOptions;
export type ReadingPrefs = { -readonly [K in ReadingKey]: (typeof readingOptions)[K][number]["value"] };
export type ThemeChoice = ReadingPrefs["theme"];

export const defaultReadingPrefs: ReadingPrefs = {
  theme: "system",
  font: "inter",
  textSize: 16,
  lineSpacing: "relaxed",
  lineWidth: "medium",
};

/** The CSS custom property each choice sets. Theme is set as `data-theme` instead. */
const cssVariables: Record<Exclude<ReadingKey, "theme">, string> = {
  font: "--read-font",
  textSize: "--read-size",
  lineSpacing: "--read-leading",
  lineWidth: "--read-measure",
};

const STORAGE_KEY = "monday.reading.v1";

/** The option for `value`, if it is one of `key`'s. */
export function readingOption<K extends ReadingKey>(key: K, value: unknown): ReadingOption<ReadingPrefs[K]> | undefined {
  const options: readonly ReadingOption<string | number>[] = readingOptions[key];
  return options.find((option) => option.value === value) as ReadingOption<ReadingPrefs[K]> | undefined;
}

export function loadReadingPrefs(): ReadingPrefs {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    const parsed: unknown = raw ? JSON.parse(raw) : null;
    if (!parsed || typeof parsed !== "object") return defaultReadingPrefs;
    const data = parsed as Record<string, unknown>;
    const keys = Object.keys(readingOptions) as ReadingKey[];
    return Object.fromEntries(
      keys.map((key) => [key, readingOption(key, data[key])?.value ?? defaultReadingPrefs[key]]),
    ) as ReadingPrefs;
  } catch {
    return defaultReadingPrefs;
  }
}

export function saveReadingPrefs(prefs: ReadingPrefs): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

function resolveTheme(theme: ThemeChoice): "light" | "dark" {
  if (theme === "light" || theme === "dark") return theme;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function applyReadingPrefs(prefs: ReadingPrefs): void {
  const root = document.documentElement;
  const resolved = resolveTheme(prefs.theme);
  root.dataset.theme = resolved;
  for (const [key, variable] of Object.entries(cssVariables) as [keyof typeof cssVariables, string][]) {
    const css = readingOption(key, prefs[key])?.css;
    if (css !== undefined) root.style.setProperty(variable, css);
  }
  // The window chrome takes the page's own background, as the theme defines it.
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  const background = getComputedStyle(root).getPropertyValue("--bg").trim();
  if (meta && background) meta.content = background;
}
