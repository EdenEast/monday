/**
 * Ledger colour themes, contrast/distinctness checks, and Appearance preferences.
 *
 * Every colour in Monday comes from the active theme's tokens. Built-in themes
 * (Paper, Night, and light and dark Sage, Sepia and High contrast) cannot be
 * edited directly; duplicating one creates a user theme stored locally in the
 * webview alongside Reading preferences.
 */

export type ThemeBase = "light" | "dark";
export type AppearanceMode = "system" | "light" | "dark";

/** The 15 main colour tokens a user sets in the Theme Editor. */
export type EditableTokenKey =
  | "bg2" | "desk" | "side" | "acs"
  | "t" | "t2" | "ln"
  | "ac" | "rec"
  | "sp0" | "sp1" | "sp2" | "sp3" | "sp4" | "sp5";

/** Derived tokens worked out from the main colours so users do not have to set them. */
export type DerivedTokenKey = "sunk" | "ctl" | "aci" | "reci" | "ok" | "unk";

export type TokenKey = EditableTokenKey | DerivedTokenKey;

export type ThemeTokens = Record<TokenKey, string>;

export type ThemeDefinition = {
  id: string;
  name: string;
  base: ThemeBase;
  builtIn?: boolean;
  /** Name of the theme this custom theme was duplicated from. */
  from?: string;
  tokens: ThemeTokens;
};

export type AppearancePrefs = {
  mode: AppearanceMode;
  lightTheme: string;
  darkTheme: string;
  customThemes: ThemeDefinition[];
};

export type ThemeWarning = {
  key: EditableTokenKey;
  short: string;
  text: string;
  fix?: string;
};

export const SPEAKER_TOKENS: readonly EditableTokenKey[] = [
  "sp0", "sp1", "sp2", "sp3", "sp4", "sp5",
];

export const SURFACE_TOKENS: readonly EditableTokenKey[] = [
  "bg2", "side", "desk", "acs",
];

export const TOKEN_LABELS: Record<EditableTokenKey, string> = {
  bg2: "Paper",
  desk: "Desk",
  side: "Side",
  acs: "Reading band",
  t: "Text",
  t2: "Secondary text",
  ln: "Lines",
  ac: "Accent",
  rec: "Recording",
  sp0: "You",
  sp1: "Speaker 2",
  sp2: "Speaker 3",
  sp3: "Speaker 4",
  sp4: "Speaker 5",
  sp5: "Speaker 6",
};

export const EDITOR_GROUPS: readonly {
  title: string;
  rows: readonly { key: EditableTokenKey; hint: string }[];
}[] = [
  {
    title: "Surfaces",
    rows: [
      { key: "bg2", hint: "Where you read" },
      { key: "desk", hint: "Top bar and meeting list" },
      { key: "side", hint: "Notes and Speakers panels" },
      { key: "acs", hint: "The line that is playing" },
    ],
  },
  {
    title: "Text",
    rows: [
      { key: "t", hint: "Transcript and labels" },
      { key: "t2", hint: "Times and hints" },
      { key: "ln", hint: "Dividers" },
    ],
  },
  {
    title: "Actions",
    rows: [
      { key: "ac", hint: "Buttons, links and the player" },
      { key: "rec", hint: "Only while recording" },
    ],
  },
  {
    title: "Speakers",
    rows: [
      { key: "sp0", hint: "Your microphone" },
      { key: "sp1", hint: "In first-spoken order" },
      { key: "sp2", hint: "" },
      { key: "sp3", hint: "" },
      { key: "sp4", hint: "" },
      { key: "sp5", hint: "" },
    ],
  },
];

export const PAPER_THEME: ThemeDefinition = {
  id: "paper",
  name: "Paper",
  base: "light",
  builtIn: true,
  tokens: {
    bg2: "#fdfcf9", desk: "#ebe8e0", side: "#f2f0ea", sunk: "#ebe8e0",
    t: "#1b1a17", t2: "#5b574e", ln: "#c9c4b8", ctl: "#8a857a",
    ac: "#2b4c7e", aci: "#ffffff", acs: "#e3e8f0",
    rec: "#b8321f", reci: "#ffffff", ok: "#2b6142", unk: "#7a766c",
    sp0: "#4f5e00", sp1: "#8a4b12", sp2: "#634596", sp3: "#a3243f",
    sp4: "#185e58", sp5: "#2d6a3e",
  },
};

export const NIGHT_THEME: ThemeDefinition = {
  id: "night",
  name: "Night",
  base: "dark",
  builtIn: true,
  tokens: {
    bg2: "#1f1e1b", desk: "#121110", side: "#1a1917", sunk: "#2c2a26",
    t: "#ece8df", t2: "#aaa69a", ln: "#3d3a34", ctl: "#77736a",
    ac: "#9db7e0", aci: "#181715", acs: "#26303f",
    rec: "#f07d65", reci: "#181715", ok: "#8cc9a4", unk: "#8f8a7e",
    sp0: "#c5dc6c", sp1: "#e5b47c", sp2: "#c3a8ef", sp3: "#e59ab4",
    sp4: "#7fd1c8", sp5: "#96d4a3",
  },
};

export const SAGE_LIGHT_THEME: ThemeDefinition = {
  id: "sage-light",
  name: "Sage",
  base: "light",
  builtIn: true,
  tokens: {
    bg2: "#fafbf7", desk: "#e3e8df", side: "#eff2eb", sunk: "#e3e8df",
    t: "#18201b", t2: "#4f5a52", ln: "#c2cbbf", ctl: "#7a8279",
    ac: "#2b5c48", aci: "#ffffff", acs: "#dfeae1",
    rec: "#b8321f", reci: "#ffffff", ok: "#386d05", unk: "#717a73",
    sp0: "#1f5575", sp1: "#8a4b12", sp2: "#634596", sp3: "#a3243f",
    sp4: "#6b5d00", sp5: "#7d3a72",
  },
};

export const SAGE_DARK_THEME: ThemeDefinition = {
  id: "sage-dark",
  name: "Sage",
  base: "dark",
  builtIn: true,
  tokens: {
    bg2: "#1b211e", desk: "#111513", side: "#171c19", sunk: "#292f2c",
    t: "#e6ece4", t2: "#a7b1a8", ln: "#36403a", ctl: "#666f69",
    ac: "#d4ec7a", aci: "#181715", acs: "#2a3527",
    rec: "#f07d65", reci: "#181715", ok: "#8cc9a4", unk: "#8b948c",
    sp0: "#9fc3f0", sp1: "#e5b47c", sp2: "#c3a8ef", sp3: "#e59ab4",
    sp4: "#7fd1c8", sp5: "#e8a0e0",
  },
};

export const SEPIA_LIGHT_THEME: ThemeDefinition = {
  id: "sepia-light",
  name: "Sepia",
  base: "light",
  builtIn: true,
  tokens: {
    bg2: "#f8f1e3", desk: "#e8dcc5", side: "#f0e7d5", sunk: "#e8dcc5",
    t: "#2a2118", t2: "#5f5447", ln: "#cdbfa6", ctl: "#847866",
    ac: "#1d5f6b", aci: "#ffffff", acs: "#dfe5da",
    rec: "#b2301c", reci: "#ffffff", ok: "#2b6142", unk: "#7e7366",
    sp0: "#4f5e00", sp1: "#8a4b12", sp2: "#634596", sp3: "#a3243f",
    sp4: "#1f4f8a", sp5: "#2d6a3e",
  },
};

export const SEPIA_DARK_THEME: ThemeDefinition = {
  id: "sepia-dark",
  name: "Sepia",
  base: "dark",
  builtIn: true,
  tokens: {
    bg2: "#231d17", desk: "#17130f", side: "#1d1813", sunk: "#312b24",
    t: "#eee2cc", t2: "#b3a58e", ln: "#40372c", ctl: "#746a5c",
    ac: "#7cc7cf", aci: "#181715", acs: "#2b3230",
    rec: "#f07d65", reci: "#181715", ok: "#8cc9a4", unk: "#968a76",
    sp0: "#c5dc6c", sp1: "#e5b47c", sp2: "#c3a8ef", sp3: "#e59ab4",
    sp4: "#9fc3f0", sp5: "#96d4a3",
  },
};

export const HIGH_CONTRAST_LIGHT_THEME: ThemeDefinition = {
  id: "high-contrast-light",
  name: "High contrast",
  base: "light",
  builtIn: true,
  tokens: {
    bg2: "#ffffff", desk: "#e6e6e6", side: "#f2f2f2", sunk: "#e6e6e6",
    t: "#000000", t2: "#333333", ln: "#8a8a8a", ctl: "#808080",
    ac: "#0037a8", aci: "#ffffff", acs: "#dbe6ff",
    rec: "#b00020", reci: "#ffffff", ok: "#2b6142", unk: "#5c5c5c",
    sp0: "#3d4800", sp1: "#7a3d00", sp2: "#55308a", sp3: "#8f1035",
    sp4: "#0d4f4a", sp5: "#1f5a2e",
  },
};

export const HIGH_CONTRAST_DARK_THEME: ThemeDefinition = {
  id: "high-contrast-dark",
  name: "High contrast",
  base: "dark",
  builtIn: true,
  tokens: {
    bg2: "#0a0a0a", desk: "#000000", side: "#121212", sunk: "#1b1b1b",
    t: "#ffffff", t2: "#d0d0d0", ln: "#5a5a5a", ctl: "#5e5e5e",
    ac: "#9cc0ff", aci: "#181715", acs: "#1c2a4a",
    rec: "#ff8a75", reci: "#181715", ok: "#8cc9a4", unk: "#a8a8a8",
    sp0: "#d8ef7a", sp1: "#ffc48a", sp2: "#d4bcff", sp3: "#ffadc8",
    sp4: "#8ce6dc", sp5: "#a8e8b5",
  },
};

/** Built-in themes in the order Appearance lists them; Paper and Night stay first as the defaults. */
export const BUILT_IN_THEMES: readonly ThemeDefinition[] = [
  PAPER_THEME, NIGHT_THEME,
  SAGE_LIGHT_THEME, SAGE_DARK_THEME,
  SEPIA_LIGHT_THEME, SEPIA_DARK_THEME,
  HIGH_CONTRAST_LIGHT_THEME, HIGH_CONTRAST_DARK_THEME,
];

/** Extra candidate colours used when suggesting distinct speaker replacements. */
const EXTRA_CANDIDATE_SPEAKERS = [
  "#9fc3f0", "#e8b04f", "#c57f9a", "#1f5575", "#7d3650",
];

const STORAGE_KEY = "monday.appearance.v1";
const LEGACY_READING_KEY = "monday.reading.v1";
const ALIKE_THRESHOLD = 0.045;

// --- Colour math (WCAG relative luminance & OKLab distance) ---

export function isValidHex(value: string): boolean {
  return /^#[0-9a-fA-F]{6}$/.test(value.trim());
}

export function normalizeHex(value: string): string | null {
  const cleaned = value.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{3}$/.test(cleaned)) {
    return `#${cleaned[0]}${cleaned[0]}${cleaned[1]}${cleaned[1]}${cleaned[2]}${cleaned[2]}`.toLowerCase();
  }
  if (/^[0-9a-fA-F]{6}$/.test(cleaned)) {
    return `#${cleaned}`.toLowerCase();
  }
  return null;
}

function rgbChannels(hex: string): [number, number, number] {
  const h = normalizeHex(hex) ?? "#000000";
  return [
    parseInt(h.slice(1, 3), 16) / 255,
    parseInt(h.slice(3, 5), 16) / 255,
    parseInt(h.slice(5, 7), 16) / 255,
  ];
}

function linearRgb(hex: string): [number, number, number] {
  const [r, g, b] = rgbChannels(hex);
  const lin = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
  return [lin(r), lin(g), lin(b)];
}

function luminance(hex: string): number {
  const [r, g, b] = linearRgb(hex);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG 2.1 contrast ratio between two hex colours (1 to 21). */
export function contrastRatio(a: string, b: string): number {
  const x = luminance(a);
  const y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

function oklab(hex: string): [number, number, number] {
  const [r, g, b] = linearRgb(hex);
  const l = Math.cbrt(0.4122 * r + 0.5363 * g + 0.0514 * b);
  const m = Math.cbrt(0.2119 * r + 0.6807 * g + 0.1074 * b);
  const s = Math.cbrt(0.0883 * r + 0.2817 * g + 0.63 * b);
  return [
    0.2105 * l + 0.7936 * m - 0.0041 * s,
    1.978 * l - 2.4286 * m + 0.4506 * s,
    0.0259 * l + 0.7828 * m - 0.8087 * s,
  ];
}

/** Hue-weighted OKLab distance; names are told apart mostly by hue. */
function colourDistance(a: string, b: string): number {
  const x = oklab(a);
  const y = oklab(b);
  return Math.hypot((x[0] - y[0]) * 0.3, x[1] - y[1], x[2] - y[2]);
}

export function mixHex(a: string, b: string, amount: number): string {
  const ha = normalizeHex(a) ?? "#000000";
  const hb = normalizeHex(b) ?? "#000000";
  const k = Math.max(0, Math.min(1, amount));
  const part = (offset: number) =>
    Math.round(
      parseInt(ha.slice(offset, offset + 2), 16) * (1 - k)
      + parseInt(hb.slice(offset, offset + 2), 16) * k,
    ).toString(16).padStart(2, "0");
  return `#${part(1)}${part(3)}${part(5)}`;
}

export function hexToHsv(hex: string): [number, number, number] {
  const [r, g, b] = rgbChannels(hex);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
  }
  return [(h * 60 + 360) % 360, max === 0 ? 0 : d / max, max];
}

export function hsvToHex(h: number, s: number, v: number): string {
  const hue = ((h % 360) + 360) % 360;
  const sat = Math.max(0, Math.min(1, s));
  const val = Math.max(0, Math.min(1, v));
  const c = val * sat;
  const x = c * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = val - c;
  let [r, g, b] = [0, 0, 0];
  if (hue < 60) [r, g, b] = [c, x, 0];
  else if (hue < 120) [r, g, b] = [x, c, 0];
  else if (hue < 180) [r, g, b] = [0, c, x];
  else if (hue < 240) [r, g, b] = [0, x, c];
  else if (hue < 300) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  const ch = (n: number) => Math.round((n + m) * 255).toString(16).padStart(2, "0");
  return `#${ch(r)}${ch(g)}${ch(b)}`;
}

/** Computes derived tokens (`sunk`, `ctl`, `aci`, `reci`, `ok`, `unk`) from the 15 main tokens. */
export function deriveTokens(editable: Record<EditableTokenKey, string>, base: ThemeBase): ThemeTokens {
  const onColor = (bg: string) => {
    const darkInk = "#181715";
    const lightInk = "#ffffff";
    return contrastRatio(lightInk, bg) >= contrastRatio(darkInk, bg) ? lightInk : darkInk;
  };

  // Control border needs >= 3:1 on desk and paper.
  let ctl = editable.ln;
  for (let i = 1; i <= 40; i++) {
    if (contrastRatio(ctl, editable.desk) >= 3.05 && contrastRatio(ctl, editable.bg2) >= 3.05) break;
    ctl = mixHex(editable.ln, editable.t, i * 0.025);
  }

  const sunk = base === "light"
    ? editable.desk
    : mixHex(editable.bg2, editable.t, 0.07);

  let ok = base === "light" ? "#2b6142" : "#8cc9a4";
  for (let i = 1; i <= 40; i++) {
    if (Math.min(...SURFACE_TOKENS.map((s) => contrastRatio(ok, editable[s]))) >= 4.5) break;
    ok = mixHex(ok, editable.t, i * 0.025);
  }

  let unk = mixHex(editable.t2, editable.bg2, 0.2);
  for (let i = 1; i <= 40; i++) {
    if (contrastRatio(unk, editable.bg2) >= 3.2) break;
    unk = mixHex(unk, editable.t, i * 0.025);
  }

  return {
    ...editable,
    sunk,
    ctl,
    aci: onColor(editable.ac),
    reci: onColor(editable.rec),
    ok,
    unk,
  };
}

/**
 * Checks a theme for readability and speaker distinctness.
 * Warnings never block saving; each warning offers an automatic fix when one exists.
 */
export function checkTheme(tokens: ThemeTokens, allThemes: readonly ThemeDefinition[]): ThemeWarning[] {
  const updated: ThemeTokens = { ...tokens };
  const out: ThemeWarning[] = [];
  const low = (c: string) => Math.min(...SURFACE_TOKENS.map((s) => contrastRatio(c, tokens[s])));
  const worstSurface = (c: string) =>
    SURFACE_TOKENS.reduce((a, s) => (contrastRatio(c, tokens[s]) < contrastRatio(c, tokens[a]) ? s : a));

  const pool = [...new Set([
    ...allThemes.flatMap((th) => [...SPEAKER_TOKENS.map((k) => th.tokens[k]), th.tokens.ac]),
    ...EXTRA_CANDIDATE_SPEAKERS,
  ])];

  const fits = (c: string, k: EditableTokenKey) =>
    low(c) >= 4.5
    && colourDistance(c, tokens.ac) >= ALIKE_THRESHOLD + 0.01
    && colourDistance(c, tokens.rec) >= ALIKE_THRESHOLD + 0.01
    && SPEAKER_TOKENS.every((o) => o === k || colourDistance(c, tokens[o]) >= ALIKE_THRESHOLD + 0.01);

  const far = (c: string, k: EditableTokenKey) =>
    Math.min(
      colourDistance(c, tokens.ac),
      colourDistance(c, tokens.rec),
      ...SPEAKER_TOKENS.filter((o) => o !== k).map((o) => colourDistance(c, updated[o])),
    );

  const swap = (k: EditableTokenKey) =>
    pool.filter((c) => fits(c, k)).sort((a, b) => far(b, k) - far(a, k))[0];

  const textChecked: readonly EditableTokenKey[] = ["t", "t2", "ac", ...SPEAKER_TOKENS];
  for (const k of textChecked) {
    const ratio = low(tokens[k]);
    if (ratio < 4.5) {
      let fix = tokens[k];
      for (let i = 1; i <= 40 && low(fix) < 4.6; i++) {
        fix = mixHex(tokens[k], tokens.t, i * 0.025);
      }
      updated[k] = fix;
      const surfaceName = TOKEN_LABELS[worstSurface(tokens[k])].toLowerCase();
      out.push({
        key: k,
        short: `Hard to read on ${surfaceName}: ${ratio.toFixed(1)}:1`,
        text: `${TOKEN_LABELS[k]} is hard to read on the ${surfaceName} (${ratio.toFixed(1)}:1). Text needs 4.5:1.`,
        fix,
      });
    }
  }

  SPEAKER_TOKENS.forEach((k, i) => {
    if (colourDistance(tokens[k], tokens.ac) < ALIKE_THRESHOLD) {
      out.push({
        key: k,
        short: "Looks like the accent",
        text: `${TOKEN_LABELS[k]} looks like the accent, so names could be mistaken for links.`,
        fix: swap(k),
      });
    }
    if (colourDistance(tokens[k], tokens.rec) < ALIKE_THRESHOLD) {
      out.push({
        key: k,
        short: "Looks like the recording red",
        text: `${TOKEN_LABELS[k]} looks like the recording red. Red should only mean recording.`,
        fix: swap(k),
      });
    }
    SPEAKER_TOKENS.slice(i + 1).forEach((o) => {
      if (colourDistance(tokens[k], tokens[o]) < ALIKE_THRESHOLD) {
        out.push({
          key: o,
          short: `Looks like ${TOKEN_LABELS[k]}`,
          text: `${TOKEN_LABELS[k]} and ${TOKEN_LABELS[o]} look alike.`,
          fix: swap(o),
        });
      }
    });
  });

  return out;
}

// --- Persistence & resolution ---

export const defaultAppearancePrefs: AppearancePrefs = {
  mode: "system",
  lightTheme: PAPER_THEME.id,
  darkTheme: NIGHT_THEME.id,
  customThemes: [],
};

function validTokens(raw: unknown): ThemeTokens | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  const editable = {} as Record<EditableTokenKey, string>;
  const keys = Object.keys(TOKEN_LABELS) as EditableTokenKey[];
  for (const k of keys) {
    const val = typeof obj[k] === "string" ? normalizeHex(obj[k]) : null;
    if (!val) return null;
    editable[k] = val;
  }
  const base: ThemeBase = luminance(editable.bg2) > 0.35 ? "light" : "dark";
  const derived = deriveTokens(editable, base);
  for (const dk of ["sunk", "ctl", "aci", "reci", "ok", "unk"] as const) {
    const val = typeof obj[dk] === "string" ? normalizeHex(obj[dk]) : null;
    if (val) derived[dk] = val;
  }
  return derived;
}

function validCustomTheme(raw: unknown): ThemeDefinition | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  if (typeof obj.id !== "string" || !obj.id.trim()) return null;
  if (BUILT_IN_THEMES.some((t) => t.id === obj.id)) return null;
  if (typeof obj.name !== "string" || !obj.name.trim()) return null;
  const base: ThemeBase = obj.base === "dark" ? "dark" : "light";
  const tokens = validTokens(obj.tokens);
  if (!tokens) return null;
  return {
    id: obj.id,
    name: obj.name.trim(),
    base,
    from: typeof obj.from === "string" ? obj.from : undefined,
    tokens,
  };
}

function legacyMode(): AppearanceMode {
  try {
    const raw = window.localStorage.getItem(LEGACY_READING_KEY);
    if (!raw) return "system";
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (parsed.theme === "light" || parsed.theme === "dark" || parsed.theme === "system") {
      return parsed.theme;
    }
  } catch {
    // Ignore corrupt legacy storage.
  }
  return "system";
}

export function loadAppearancePrefs(): AppearancePrefs {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return { ...defaultAppearancePrefs, mode: legacyMode() };
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (!parsed || typeof parsed !== "object") return defaultAppearancePrefs;
    const mode: AppearanceMode =
      parsed.mode === "light" || parsed.mode === "dark" || parsed.mode === "system"
        ? parsed.mode
        : "system";
    const customThemes = Array.isArray(parsed.customThemes)
      ? parsed.customThemes.map(validCustomTheme).filter((x): x is ThemeDefinition => x !== null)
      : [];
    const all = [...BUILT_IN_THEMES, ...customThemes];
    const lightTheme = typeof parsed.lightTheme === "string" && all.some((t) => t.id === parsed.lightTheme && t.base === "light")
      ? parsed.lightTheme
      : PAPER_THEME.id;
    const darkTheme = typeof parsed.darkTheme === "string" && all.some((t) => t.id === parsed.darkTheme && t.base === "dark")
      ? parsed.darkTheme
      : NIGHT_THEME.id;
    return { mode, lightTheme, darkTheme, customThemes };
  } catch {
    return defaultAppearancePrefs;
  }
}

export function saveAppearancePrefs(prefs: AppearancePrefs): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

export function allThemesOf(prefs: AppearancePrefs): ThemeDefinition[] {
  return [...BUILT_IN_THEMES, ...prefs.customThemes];
}

export function resolveActiveTheme(prefs: AppearancePrefs): ThemeDefinition {
  const effectiveBase: ThemeBase =
    prefs.mode === "light" || prefs.mode === "dark"
      ? prefs.mode
      : window.matchMedia("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light";
  const wantedId = effectiveBase === "dark" ? prefs.darkTheme : prefs.lightTheme;
  const all = allThemesOf(prefs);
  return all.find((t) => t.id === wantedId) ?? (effectiveBase === "dark" ? NIGHT_THEME : PAPER_THEME);
}

/** Writes all Ledger tokens onto `:root` and updates `data-theme` and `theme-color`. */
export function applyTheme(theme: ThemeDefinition): void {
  const root = document.documentElement;
  root.dataset.theme = theme.base;
  root.style.colorScheme = theme.base;
  for (const [key, value] of Object.entries(theme.tokens)) {
    root.style.setProperty(`--${key}`, value);
  }
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) meta.content = theme.tokens.desk;
}

/** Inline CSS variables for miniature theme cards and live previews. */
export function themeCssVars(tokens: ThemeTokens): Record<string, string> {
  const vars: Record<string, string> = {};
  for (const [key, value] of Object.entries(tokens)) {
    vars[`--${key}`] = value;
  }
  return vars;
}

/** Creates a duplicate of an existing theme ready to open in the editor. */
export function duplicateTheme(source: ThemeDefinition, existing: readonly ThemeDefinition[]): ThemeDefinition {
  const usedNames = new Set(existing.map((t) => t.name.toLowerCase()));
  let name = `${source.name} copy`;
  let n = 2;
  while (usedNames.has(name.toLowerCase())) {
    name = `${source.name} copy ${n++}`;
  }
  return {
    id: `custom-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    name,
    base: source.base,
    from: source.name,
    tokens: { ...source.tokens },
  };
}

/** Exports a theme to a downloadable `.monday-theme.json` file. */
export function exportThemeFile(theme: ThemeDefinition): void {
  const payload = {
    format: "monday-ledger-theme",
    version: 1,
    name: theme.name,
    base: theme.base,
    from: theme.from,
    tokens: theme.tokens,
  };
  const blob = new Blob([JSON.stringify(payload, null, 2)], { type: "application/json" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = `${theme.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "theme"}.monday-theme.json`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** Parses an imported theme JSON string into a new custom ThemeDefinition. */
export function parseThemeFile(json: string): ThemeDefinition {
  const parsed = JSON.parse(json) as Record<string, unknown>;
  if (!parsed || typeof parsed !== "object") throw new Error("Theme file is not valid JSON.");
  const name = typeof parsed.name === "string" && parsed.name.trim() ? parsed.name.trim() : "Imported theme";
  const tokens = validTokens(parsed.tokens ?? parsed);
  if (!tokens) throw new Error("Theme file is missing required colour tokens.");
  const base: ThemeBase = parsed.base === "dark" || parsed.base === "light"
    ? parsed.base
    : luminance(tokens.bg2) > 0.35
      ? "light"
      : "dark";
  return {
    id: `custom-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    name,
    base,
    from: typeof parsed.from === "string" ? parsed.from : "Imported file",
    tokens,
  };
}
