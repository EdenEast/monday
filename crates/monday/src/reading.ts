/**
 * Reading typography preferences, stored locally in the webview.
 *
 * Colour themes live in `theme.ts` (Settings › Appearance). `readingOptions` is
 * the single list of every typography choice: its stored value, its label in
 * Settings, and the CSS value it sets.
 */
type ReadingOption<V extends string | number> = { value: V; label: string; css: string };

const interStack = '"Inter Variable", system-ui, sans-serif';

export const readingOptions = {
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
    { value: "relaxed", label: "Relaxed", css: "1.7" },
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

export const defaultReadingPrefs: ReadingPrefs = {
  font: "inter",
  textSize: 16,
  lineSpacing: "relaxed",
  lineWidth: "medium",
};

/** The CSS custom property each choice sets. */
const cssVariables: Record<ReadingKey, string> = {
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

/** Extracts valid reading preferences from an untrusted object (such as an imported file). */
export function parseReadingPrefs(data: Record<string, unknown>): Partial<ReadingPrefs> {
  const patch: Partial<ReadingPrefs> = {};
  const font = readingOption("font", data.font)?.value;
  if (font !== undefined) patch.font = font;
  const textSize = readingOption("textSize", data.textSize)?.value;
  if (textSize !== undefined) patch.textSize = textSize;
  const lineSpacing = readingOption("lineSpacing", data.lineSpacing)?.value;
  if (lineSpacing !== undefined) patch.lineSpacing = lineSpacing;
  const lineWidth = readingOption("lineWidth", data.lineWidth)?.value;
  if (lineWidth !== undefined) patch.lineWidth = lineWidth;
  return patch;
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

export function applyReadingPrefs(prefs: ReadingPrefs): void {
  const root = document.documentElement;
  for (const [key, variable] of Object.entries(cssVariables) as [ReadingKey, string][]) {
    const css = readingOption(key, prefs[key])?.css;
    if (css !== undefined) root.style.setProperty(variable, css);
  }
}
