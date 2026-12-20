/**
 * The themes to choose from: the ones that come with Monday (`themes/*.css`)
 * and the person's own, which are files in their data folder, with their CSS
 * snippets. `theme.ts` puts the chosen ones on the page.
 *
 * As in Obsidian, a theme is a stylesheet that sets variables under
 * `.theme-light` and `.theme-dark`, and may restyle anything else.
 */
import { useSyncExternalStore } from "react";
import { api } from "./api";
import type { UserCss } from "./bindings";
import border from "./themes/border.css?raw";
import carbon from "./themes/carbon.css?raw";
import catppuccin from "./themes/catppuccin.css?raw";
import coffee from "./themes/coffee.css?raw";
import crimson from "./themes/crimson.css?raw";
import standard from "./themes/default.css?raw";
import dracula from "./themes/dracula.css?raw";
import everforest from "./themes/everforest.css?raw";
import expresso from "./themes/expresso.css?raw";
import forest from "./themes/forest.css?raw";
import gruvbox from "./themes/gruvbox.css?raw";
import harbor from "./themes/harbor.css?raw";
import highContrast from "./themes/high-contrast.css?raw";
import horizon from "./themes/horizon.css?raw";
import mochaDark from "./themes/mocha-dark.css?raw";
import mulberry from "./themes/mulberry.css?raw";
import neutral from "./themes/neutral.css?raw";
import nightfox from "./themes/nightfox.css?raw";
import nord from "./themes/nord.css?raw";
import nordic from "./themes/nordic.css?raw";
import pandaSyntax from "./themes/panda-syntax.css?raw";
import paper from "./themes/paper.css?raw";
import parchment from "./themes/parchment.css?raw";
import rosePine from "./themes/rose-pine.css?raw";
import sage from "./themes/sage.css?raw";
import sepia from "./themes/sepia.css?raw";
import sonokaiEspresso from "./themes/sonokai-espresso.css?raw";
import tokyoNight from "./themes/tokyo-night.css?raw";
import typewriter from "./themes/typewriter.css?raw";

export type ThemeScheme = "light" | "dark";

export type Theme = {
  name: string;
  /** Who made it, when that is known. */
  by: string | null;
  about: string;
  css: string;
  /** It is a file of the person's. */
  yours: boolean;
};

export const DEFAULT_THEME = "Default";

const bundled: readonly Theme[] = ([
  [DEFAULT_THEME, "Monday", "Monday’s own look.", standard],
  ["Paper", "Monday", "Warm paper by day and warm charcoal by night, with an ink-blue accent.", paper],
  ["Sage", "Monday", "Soft greens. The dark version has a lime accent.", sage],
  ["Sepia", "Monday", "Old book pages, with a teal accent.", sepia],
  ["High contrast", "Monday", "Black and white, with strong lines between areas.", highContrast],
  ["Typewriter", "Monday", "Changes more than colour: a typewriter face, square corners and a ruled title.", typewriter],
  ["Border", "Border palette", "Clean greys with an indigo accent.", border],
  ["Carbon", "Chroma", "Near-black and white, with a bright blue accent.", carbon],
  ["Catppuccin", "Catppuccin palette", "Soothing pastels: Latte in light, Mocha in dark.", catppuccin],
  ["Coffee", "Bearded palette", "Dark roast with a coral accent. It has no light version.", coffee],
  ["Crimson", "Chroma", "Rosy greys with a red accent.", crimson],
  ["Dracula", "Dracula palette", "Dark purple with bright accents. It has no light version.", dracula],
  ["Everforest", "Everforest palette", "Soft forest greens on warm cream or slate.", everforest],
  ["Expresso", "Chroma", "Cream and espresso, with a terracotta accent.", expresso],
  ["Forest", "Chroma", "Quiet greens, from mist to deep woods.", forest],
  ["Gruvbox", "Gruvbox palette", "Retro, warm and earthy.", gruvbox],
  ["Harbor", "Chroma", "Sand by day and deep navy by night.", harbor],
  ["Horizon", "Horizon palette", "Dusky blue-grey with a warm pink accent. It has no light version.", horizon],
  ["Mocha Dark", "COSMIC palette", "Warm cocoa with a pale blue accent. It has no light version.", mochaDark],
  ["Mulberry", "Chroma", "Plum and blush, with a pink accent.", mulberry],
  ["Neutral", "Chroma", "Cool greys with a blue accent.", neutral],
  ["Nightfox", "Nightfox palette", "Deep blue by night. The light version is Dayfox, its warm partner.", nightfox],
  ["Nord", "Nord palette", "Cool, quiet arctic blues.", nord],
  ["Nordic", "Nordic palette", "Nord, but darker and quieter. It has no light version.", nordic],
  ["Panda Syntax", "Panda Syntax palette", "Plain greys with playful accents.", pandaSyntax],
  ["Parchment", "Chroma", "Aged paper and warm brown, with an amber accent.", parchment],
  ["Rosé Pine", "Rosé Pine palette", "Muted rose and pine: Dawn in light, the main palette in dark.", rosePine],
  ["Sonokai Espresso", "Sonokai palette", "Roasted browns by night, with a teal accent. By day it is Expresso, in cream.", sonokaiEspresso],
  ["Tokyo Night", "Tokyo Night palette", "City lights on deep indigo. It has no light version.", tokyoNight],
] as const).map(([name, by, about, css]) => ({ name, by, about, css, yours: false }));

/** The person's files. `null` until they are first read. */
let userCss: UserCss | null = null;
const watchers = new Set<() => void>();

/** Reads the person's files again. */
export async function readUserCss(): Promise<UserCss> {
  const read = await api.userCss();
  // Most reads find nothing new, and should then not redraw the window.
  if (JSON.stringify(read) !== JSON.stringify(userCss)) {
    userCss = read;
    for (const watcher of watchers) watcher();
  }
  return read;
}

function watch(changed: () => void) {
  watchers.add(changed);
  return () => watchers.delete(changed);
}

export function useUserCss(): UserCss | null {
  return useSyncExternalStore(watch, () => userCss);
}

/** Every theme, after Default the person's first. Theirs replaces Monday's of the same name, but never Default. */
export function allThemes(user: UserCss | null): readonly Theme[] {
  const own = (user?.themes ?? []).filter(({ name }) => name !== DEFAULT_THEME)
    .map(({ name, author, css }) => ({ name, by: author, about: "", css, yours: true }));
  const [first, ...others] = bundled.filter(({ name }) => !own.some((theme) => theme.name === name));
  return [first, ...own, ...others];
}

type Vars = Readonly<Record<string, string>>;

/** A theme's variables in each scheme. A scheme it has no version for is `null`. */
type ThemeVars = Record<ThemeScheme, Vars | null>;

/** The style rules that apply now, also those inside `@media`, `@supports` and `@layer`. */
function* styleRules(rules: CSSRuleList): Generator<CSSStyleRule> {
  for (const rule of rules) {
    if (rule instanceof CSSStyleRule) yield rule;
    else if (rule instanceof CSSMediaRule && !matchMedia(rule.conditionText).matches) continue;
    else if (rule instanceof CSSSupportsRule && !CSS.supports(rule.conditionText)) continue;
    else if (rule instanceof CSSGroupingRule) yield* styleRules(rule.cssRules);
  }
}

const parsed = new Map<string, ThemeVars>();

/** Reads a theme's variables without applying it, for its preview and to tell which schemes it has. */
export function themeVars(css: string): ThemeVars {
  const known = parsed.get(css);
  if (known) return known;
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(css);
  const named = { light: false, dark: false };
  // `body` is for both schemes, and weaker than a scheme's class wherever it stands.
  const vars: Record<"body" | ThemeScheme, Record<string, string>> = { body: {}, light: {}, dark: {} };
  for (const rule of styleRules(sheet.cssRules)) {
    const selectors = rule.selectorText.split(",").map((selector) => selector.trim());
    const set = (into: Record<string, string>) => {
      for (const name of rule.style) if (name.startsWith("--")) into[name] = rule.style.getPropertyValue(name);
    };
    if (selectors.includes("body")) set(vars.body);
    for (const scheme of ["light", "dark"] as const) {
      if (new RegExp(`\\.theme-${scheme}(?![\\w-])`).test(rule.selectorText)) named[scheme] = true;
      if (selectors.some((one) => one === `.theme-${scheme}` || one === `body.theme-${scheme}`)) set(vars[scheme]);
    }
  }
  // It is for one scheme if it names only that one, and has no colours for both.
  const coloursBoth = Object.keys(vars.body).some((name) => !/^--(font|radius)-/.test(name));
  const has = (scheme: ThemeScheme, other: ThemeScheme) => named[scheme] || !named[other] || coloursBoth;
  const result = {
    light: has("light", "dark") ? { ...vars.body, ...vars.light } : null,
    dark: has("dark", "light") ? { ...vars.body, ...vars.dark } : null,
  };
  parsed.set(css, result);
  return result;
}

/** Every variable a preview needs. One the theme leaves out has Default's, whatever theme is in use. */
export function previewVars(theme: Theme, scheme: ThemeScheme): Vars {
  return { ...themeVars(standard)[scheme], ...themeVars(theme.css)[scheme] };
}
