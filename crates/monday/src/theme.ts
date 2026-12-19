/**
 * Appearance preferences for Monday's two colour schemes: default Light and
 * default Dark (plus Match system), and optional speaker-name colouring.
 *
 * Colour tokens live in `styles/tokens.css` (`:root` and `:root[data-theme="dark"]`).
 * Older stored theme selections (`monday.appearance.v1`, `monday.appearance.v2`,
 * `monday.appearance.v3` without `colourSpeakerNames`, and `monday.reading.v1`)
 * are migrated safely so custom or retired theme IDs never crash or remain active.
 */

export type ThemeScheme = "light" | "dark";
export type AppearanceMode = "system" | "light" | "dark";

export type AppearancePrefs = {
  mode: AppearanceMode;
  /** Colours speaker names in transcripts, note citations, and the Speakers panel. */
  colourSpeakerNames: boolean;
};

export const defaultAppearancePrefs: AppearancePrefs = {
  mode: "system",
  colourSpeakerNames: true,
};

const STORAGE_KEY = "monday.appearance.v3";
const LEGACY_V2_KEY = "monday.appearance.v2";
const LEGACY_V1_KEY = "monday.appearance.v1";
const LEGACY_READING_KEY = "monday.reading.v1";

/** Inline CSS variables removed when migrating off legacy per-theme inline overrides. */
const LEGACY_INLINE_TOKENS = [
  "bg2", "desk", "side", "sunk", "t", "t2", "ln", "ctl",
  "ac", "aci", "acs", "rec", "reci", "ok", "unk",
  "sp0", "sp1", "sp2", "sp3", "sp4", "sp5",
] as const;

const THEME_COLOR: Record<ThemeScheme, string> = {
  light: "#f6f6f6",
  dark: "#262626",
};

function parseMode(value: unknown): AppearanceMode | null {
  return value === "light" || value === "dark" || value === "system" ? value : null;
}

function parseBool(value: unknown): boolean | null {
  return typeof value === "boolean" ? value : null;
}

function readObjectFromKey(key: string): Record<string, unknown> | null {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") return null;
    return parsed as Record<string, unknown>;
  } catch {
    return null;
  }
}

function readModeFromKey(key: string, field: "mode" | "theme"): AppearanceMode | null {
  const parsed = readObjectFromKey(key);
  return parsed ? parseMode(parsed[field]) : null;
}

/**
 * Loads Appearance preferences, safely migrating persisted v3/v2/v1/reading
 * choices (including retired built-in or custom themes) to `{ mode, colourSpeakerNames }`.
 */
export function loadAppearancePrefs(): AppearancePrefs {
  try {
    const current = readObjectFromKey(STORAGE_KEY);
    const currentMode = current ? parseMode(current.mode) : null;
    if (current !== null && currentMode !== null) {
      const colourSpeakerNames = parseBool(current.colourSpeakerNames);
      if (colourSpeakerNames !== null) {
        return { mode: currentMode, colourSpeakerNames };
      }
      const migratedCurrent: AppearancePrefs = {
        mode: currentMode,
        colourSpeakerNames: defaultAppearancePrefs.colourSpeakerNames,
      };
      saveAppearancePrefs(migratedCurrent);
      return migratedCurrent;
    }

    const migrated =
      readModeFromKey(LEGACY_V2_KEY, "mode")
      ?? readModeFromKey(LEGACY_V1_KEY, "mode")
      ?? readModeFromKey(LEGACY_READING_KEY, "theme")
      ?? defaultAppearancePrefs.mode;

    const prefs: AppearancePrefs = {
      mode: migrated,
      colourSpeakerNames: defaultAppearancePrefs.colourSpeakerNames,
    };
    saveAppearancePrefs(prefs);
    return prefs;
  } catch {
    return defaultAppearancePrefs;
  }
}

export function saveAppearancePrefs(prefs: AppearancePrefs): void {
  try {
    const mode = parseMode(prefs.mode) ?? defaultAppearancePrefs.mode;
    const colourSpeakerNames = parseBool(prefs.colourSpeakerNames) ?? defaultAppearancePrefs.colourSpeakerNames;
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify({ mode, colourSpeakerNames }));
    window.localStorage.removeItem(LEGACY_V2_KEY);
    window.localStorage.removeItem(LEGACY_V1_KEY);
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

export function resolveActiveScheme(prefs: AppearancePrefs): ThemeScheme {
  if (prefs.mode === "light" || prefs.mode === "dark") return prefs.mode;
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

/** Applies the Light or Dark V13 scheme and speaker-name colour state on `:root`. */
export function applyTheme(
  scheme: ThemeScheme,
  colourSpeakerNames = defaultAppearancePrefs.colourSpeakerNames,
): void {
  const root = document.documentElement;
  for (const key of LEGACY_INLINE_TOKENS) {
    root.style.removeProperty(`--${key}`);
  }
  root.dataset.theme = scheme;
  root.dataset.colourSpeakerNames = colourSpeakerNames ? "true" : "false";
  root.style.colorScheme = scheme;
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) meta.content = THEME_COLOR[scheme];
}
