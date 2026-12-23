import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Check, ChevronLeft, Plus, Search, X } from "lucide-react";
import { useRef, useState, type CSSProperties, type ReactNode } from "react";
import { api } from "./api";
import { useShell } from "./shell";
import { alwaysListed, isListed, themeKey, type AppearancePrefs } from "./theme";
import { allThemes, previewVars, readUserCss, themeVars, useUserCss, type Theme, type ThemeScheme } from "./themes";

const SCHEMES = [["light", "Light"], ["dark", "Dark"]] as const;

/** The scheme a theme is limited to, if it has only one version. */
function onlyScheme(theme: Theme): ThemeScheme | null {
  const { light, dark } = themeVars(theme.css);
  return light && dark ? null : light ? "light" : "dark";
}

/** A theme page's line under its name: "Dracula palette · dark only" */
function aboutLine(theme: Theme): string {
  const only = onlyScheme(theme);
  return [theme.by ?? "In your themes folder", only && `${only} only`].filter(Boolean).join(" · ");
}

/** The modes a theme has a version for, together on the left, apart from the list button. */
function Modes({ theme }: { theme: Theme }) {
  const { light, dark } = themeVars(theme.css);
  return (
    <span className="theme-modes">
      {dark && <small>Dark</small>}
      {light && <small>Light</small>}
    </span>
  );
}

/** Monday's window in a theme's colours. */
function Preview({ theme, scheme }: { theme: Theme; scheme: ThemeScheme }) {
  return (
    <span className="theme-mini" style={previewVars(theme, scheme) as CSSProperties} aria-hidden="true">
      <i /><i><u /><u /><u /></i><i><u /><u /><u /><u /></i><i><u /><u /><u /><u /><u /><u /></i>
    </span>
  );
}

/** Every theme with a preview, to add to the list in Settings. Each has a page of its own, to use it or to copy it. */
export function ThemeBrowser({ open, setOpen, appearance, updateAppearance, desktop, strip, run }: {
  open: boolean;
  setOpen: (open: boolean) => void;
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  /** The person can reach their themes folder. */
  desktop: boolean;
  /** A phone's recording controls, which must stay in sight. */
  strip: ReactNode;
  run: (request: Promise<unknown>) => void;
}) {
  const { dark } = useShell();
  const { added } = appearance;
  const inUse = (theme: Theme) => SCHEMES.some(([scheme]) => appearance[themeKey[scheme]] === theme.name);
  /** In use for every scheme it has, so there is nothing more to use it for. */
  const fullyInUse = (theme: Theme) => SCHEMES.every(([scheme]) => !themeVars(theme.css)[scheme] || appearance[themeKey[scheme]] === theme.name);
  const themes = allThemes(useUserCss());
  const [query, setQuery] = useState("");
  const [shownName, setShownName] = useState<string | null>(null);
  const content = useRef<HTMLDivElement>(null);
  const shown = themes.find(({ name }) => name === shownName);
  const found = themes.filter(({ name, by, about }) => `${name} ${by ?? ""} ${about}`.toLowerCase().includes(query.trim().toLowerCase()));

  /** Adds the theme to the list in Settings, or takes it out. */
  function setListed({ name }: Theme, listed: boolean) {
    const others = added.filter((other) => other !== name);
    updateAppearance({ added: listed ? [...others, name] : others });
  }

  /** The theme becomes the light theme, the dark theme, or both, for each version it has. */
  function useFor(name: string, css: string): Partial<AppearancePrefs> {
    return Object.fromEntries(SCHEMES.filter(([scheme]) => themeVars(css)[scheme]).map(([scheme]) => [themeKey[scheme], name]));
  }

  /** A built-in theme joins the list, so that it is still there after a change to another. */
  function use(theme: Theme) {
    updateAppearance({ ...useFor(theme.name, theme.css), ...(!isListed(theme, added) && { added: [...added, theme.name] }) });
  }

  function back(from: Theme) {
    setShownName(null);
    // The page's button is gone once the list is back.
    requestAnimationFrame(() => content.current?.querySelector<HTMLElement>(`[data-theme-name="${CSS.escape(from.name)}"]`)?.focus());
  }

  async function copy(theme: Theme) {
    const name = await api.copyTheme(theme.name, theme.css);
    await readUserCss();
    updateAppearance(useFor(name, theme.css));
    setShownName(name);
    await api.openCssFolder("themes");
  }

  return (
    <Dialog open={open} onOpenChange={(wanted, details) => {
      // Escape and Back go one step at a time.
      if (!wanted && shown && details.reason === "escape-key") return back(shown);
      if (!wanted) setShownName(null);
      setOpen(wanted);
    }}>
      <DialogBackdrop className="backdrop" />
      <DialogContent ref={content} className="dialog theme-browser" data-agent-hidden="" tabIndex={-1} initialFocus={() => content.current}>
        {strip}
        <div className="theme-browser-head">
          {shown ? (
            <button type="button" className="btn ghost" autoFocus onClick={() => back(shown)}>
              <ChevronLeft size={16} aria-hidden="true" /> Themes
            </button>
          ) : (
            <label className="search">
              <Search size={15} aria-hidden="true" />
              <input type="search" aria-label="Search themes" placeholder="Search themes" value={query}
                onChange={(event) => setQuery(event.target.value)} />
            </label>
          )}
          <span className="sp" />
          <DialogClose className="icon-btn" aria-label="Close themes"><X size={16} aria-hidden="true" /></DialogClose>
        </div>
        <div className="theme-browser-body" key={shown?.name}>
          {shown ? (
            <>
              <div className="theme-about">
                <div>
                  <DialogTitle>{shown.name}</DialogTitle>
                  <p>{aboutLine(shown)}</p>
                </div>
                {desktop && !shown.yours && (
                  <button type="button" className="btn" onClick={() => run(copy(shown))}>Make a copy to edit</button>
                )}
                {!inUse(shown) && !alwaysListed(shown) && (
                  <button type="button" className="btn" onClick={() => setListed(shown, !isListed(shown, added))}>
                    {isListed(shown, added) ? "Remove from list" : "Add to list"}
                  </button>
                )}
                {fullyInUse(shown)
                  ? <button type="button" className="btn" disabled>In use</button>
                  : <button type="button" className="btn primary" onClick={() => use(shown)}>Use this theme</button>}
              </div>
              <div className="theme-shots">
                {SCHEMES.filter(([scheme]) => themeVars(shown.css)[scheme]).map(([scheme, label]) => (
                  <figure key={scheme}><Preview theme={shown} scheme={scheme} /><figcaption>{label}</figcaption></figure>
                ))}
              </div>
              {shown.about !== "" && <p>{shown.about}</p>}
            </>
          ) : (
            <>
              <DialogTitle className="sr-only">Themes</DialogTitle>
              <div className="theme-grid">
                {found.map((theme) => {
                  const listed = isListed(theme, added);
                  const label = alwaysListed(theme) ? `${theme.name} is always in your list`
                    : listed ? `Remove ${theme.name} from list` : `Add ${theme.name} to list`;
                  return (
                    <div key={theme.name} className="theme-card">
                      <button type="button" className="theme-open" data-theme-name={theme.name}
                        aria-current={inUse(theme) || undefined} onClick={() => setShownName(theme.name)}>
                        <Preview theme={theme} scheme={onlyScheme(theme) ?? (dark ? "dark" : "light")} />
                        <span className="theme-card-text">
                          <strong>{theme.name}</strong>
                          <Modes theme={theme} />
                        </span>
                      </button>
                      {inUse(theme) ? <em>In use</em> : (
                        <button type="button" className="icon-btn" aria-label={label} title={label}
                          disabled={alwaysListed(theme)} onClick={() => setListed(theme, !listed)}>
                          {listed ? <Check size={16} aria-hidden="true" /> : <Plus size={16} aria-hidden="true" />}
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
              {found.length === 0 && <p className="no-results">No themes match “{query.trim()}”.</p>}
            </>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
