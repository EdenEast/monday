import { FolderOpen, Monitor, Moon, RefreshCw, Sun } from "lucide-react";
import { useEffect, useId, useState, type ReactNode } from "react";
import { api } from "./api";
import type { UserCss } from "./bindings";
import { useShell } from "./shell";
import { chosenTheme, faintText, isListed, shownColour, themeKey, type AppearanceMode, type AppearancePrefs } from "./theme";
import { ThemeBrowser } from "./ThemeBrowser";
import { allThemes, readUserCss, themeVars, useUserCss, type Theme, type ThemeScheme } from "./themes";

const MODES: readonly { value: AppearanceMode; label: string; icon: ReactNode }[] = [
  { value: "system", label: "Match system", icon: <Monitor size={16} aria-hidden="true" /> },
  { value: "dark", label: "Dark", icon: <Moon size={16} aria-hidden="true" /> },
  { value: "light", label: "Light", icon: <Sun size={16} aria-hidden="true" /> },
];

type Run = (request: Promise<unknown>) => void;

/** Why the theme does not look as expected, or that it is hard to read. */
function themeNote(appearance: AppearancePrefs, scheme: ThemeScheme, user: UserCss, faint: readonly string[]): string | null {
  const theme = chosenTheme(appearance, scheme, user);
  if (!("problem" in theme)) {
    return faint.length > 0 ? `In this look, ${new Intl.ListFormat("en-GB").format(faint)} may be too faint to read easily.` : null;
  }
  const name = appearance[themeKey[scheme]];
  switch (theme.problem) {
    case "missing": return `${name} is not in your themes folder. Monday shows Default until it is back.`;
    case "empty": return `${name} has an empty theme.css. Monday shows Default until it is fixed.`;
    case "noScheme": return `${name} has no ${scheme} version. Monday shows Default while you use ${scheme}.`;
  }
}

/** The theme for one scheme. It offers the listed themes that have a version for that scheme. */
function ThemePicker({ scheme, label, themes, appearance, updateAppearance }: {
  scheme: ThemeScheme;
  label: string;
  themes: readonly Theme[];
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
}) {
  const id = useId();
  const key = themeKey[scheme];
  const chosen = appearance[key];
  const offered = themes.filter(({ css }) => themeVars(css)[scheme]);
  return (
    <div className="field">
      <div>
        <label className="field-label" htmlFor={id}><strong>{label}</strong></label>
      </div>
      <div className="field-ctl">
        <select id={id} value={chosen} onChange={(event) => updateAppearance({ [key]: event.target.value })}>
          {!offered.some(({ name }) => name === chosen) && <option>{chosen}</option>}
          {offered.map(({ name }) => <option key={name}>{name}</option>)}
        </select>
      </div>
    </div>
  );
}

/** The first comment in a snippet says what it does. */
const snippetAbout = (css: string) => css.match(/^\s*\/\*+\s*([\s\S]*?)\s*\*\//)?.[1];

/** The person's own CSS files, which go on top of any theme. */
function Snippets({ user, on, setOn, run }: {
  user: UserCss;
  on: readonly string[];
  setOn: (names: readonly string[]) => void;
  run: Run;
}) {
  const [said, setSaid] = useState("");

  async function reload() {
    const { snippets } = await readUserCss();
    setSaid(`${snippets.length} ${snippets.length === 1 ? "snippet" : "snippets"} found.`);
  }

  return (
    <>
      <div className="snippets-head">
        <div className="settings-group">CSS snippets</div>
        <button type="button" className="icon-btn" aria-label="Reload snippets" title="Reload snippets" onClick={() => run(reload())}>
          <RefreshCw size={16} aria-hidden="true" />
        </button>
        <button type="button" className="icon-btn" aria-label="Open snippets folder" title="Open snippets folder"
          onClick={() => run(api.openCssFolder("snippets"))}>
          <FolderOpen size={16} aria-hidden="true" />
        </button>
      </div>
      {user.snippets.map(({ name, css }) => (
        <div key={name} className="field">
          <div>
            <strong>{name}</strong>
            <small>{snippetAbout(css)}</small>
          </div>
          <button type="button" className="toggle" role="switch" aria-label={name} aria-checked={on.includes(name)}
            onClick={() => setOn(on.includes(name) ? on.filter((other) => other !== name) : [...on, name])} />
        </div>
      ))}
      <p className="appear-reading-note" role="status">
        {said || "Small CSS files in your snippets folder. They go on top of any theme."}
      </p>
    </>
  );
}

/** Settings › Appearance: light or dark, a theme for each, and the person's own changes to it. */
export function AppearancePage({
  appearance,
  updateAppearance,
  openWelcome,
  desktop,
  strip,
  run,
}: {
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  openWelcome: () => void;
  /** A phone keeps other apps out of Monday's folder, so it has no files of the person's. */
  desktop: boolean;
  /** A phone's recording controls, for what covers Settings. */
  strip: ReactNode;
  run: Run;
}) {
  const scheme = useShell().dark ? "dark" : "light";
  const user = useUserCss();
  const themes = allThemes(user).filter((theme) => isListed(theme, appearance.added));
  const [browsing, setBrowsing] = useState(false);
  // What the page looks like now. The app applies the appearance before the paint, so before this.
  const [look, setLook] = useState<{ accent: string; faint: readonly string[] }>({ accent: "#000000", faint: [] });
  useEffect(() => setLook({ accent: shownColour("--interactive-accent"), faint: faintText() }), [appearance, scheme, user]);
  const note = user && themeNote(appearance, scheme, user, look.faint);
  const accentId = useId();
  const speakerColoursId = useId();
  const speakerColoursDescId = useId();

  return (
    <div className="appear-page">
      <div className="dbody-head">
        <div>
          <h3>Appearance</h3>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Light or dark</strong>
        </div>
        <div className="theme-choices" role="group" aria-label="Light or dark">
          {MODES.map((m) => (
            <button
              key={m.value}
              type="button"
              className={appearance.mode === m.value ? "theme-choice on" : "theme-choice"}
              aria-pressed={appearance.mode === m.value}
              onClick={() => updateAppearance({ mode: m.value })}
            >
              {m.icon}
              {m.label}
            </button>
          ))}
        </div>
      </div>

      <ThemePicker scheme="light" label="Light theme" themes={themes} appearance={appearance} updateAppearance={updateAppearance} />
      <ThemePicker scheme="dark" label="Dark theme" themes={themes} appearance={appearance} updateAppearance={updateAppearance} />

      <div className="field">
        <div>
          <strong>More themes</strong>
          <small>Browse has more themes to add to these lists.</small>
        </div>
        <div className="field-ctl">
          <button type="button" className="btn" onClick={() => setBrowsing(true)}>Browse</button>
          {desktop && (
            <button type="button" className="icon-btn" aria-label="Open themes folder" title="Open themes folder"
              onClick={() => run(api.openCssFolder("themes"))}>
              <FolderOpen size={16} aria-hidden="true" />
            </button>
          )}
        </div>
      </div>

      <div className="field">
        <div>
          <label className="field-label" htmlFor={accentId}><strong>Accent colour</strong></label>
          <small>{appearance.accent === null ? "Set by the theme." : "Your colour, in every theme."}</small>
        </div>
        <div className="field-ctl">
          {appearance.accent !== null && (
            <button type="button" className="btn ghost" onClick={() => updateAppearance({ accent: null })}>Use the theme’s</button>
          )}
          <input id={accentId} type="color" className="accent-input" value={appearance.accent ?? look.accent}
            onChange={(event) => updateAppearance({ accent: event.target.value })} />
        </div>
      </div>

      <div className="field">
        <div>
          <label className="field-label" htmlFor={speakerColoursId}>
            <strong>Colour speaker names</strong>
          </label>
          <small id={speakerColoursDescId}>
            Uses distinct colours for speaker names.
          </small>
        </div>
        <button
          id={speakerColoursId}
          type="button"
          className="toggle"
          role="switch"
          aria-checked={appearance.colourSpeakerNames}
          aria-describedby={speakerColoursDescId}
          onClick={() => updateAppearance({ colourSpeakerNames: !appearance.colourSpeakerNames })}
        />
      </div>

      <div className="field">
        <div>
          <strong>Setup guide</strong>
          <small>Re-opens the initial setup.</small>
        </div>
        <button type="button" className="btn" onClick={openWelcome}>Run setup guide</button>
      </div>

      {note && <p className="theme-note" role="status">{note}</p>}

      {desktop && user && (
        <Snippets user={user} on={appearance.snippets} setOn={(snippets) => updateAppearance({ snippets })} run={run} />
      )}

      <ThemeBrowser open={browsing} setOpen={setBrowsing} appearance={appearance}
        updateAppearance={updateAppearance} desktop={desktop} strip={strip} run={run} />
    </div>
  );
}
