import { useMemo, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import {
  allThemesOf,
  checkTheme,
  contrastRatio,
  deriveTokens,
  duplicateTheme,
  EDITOR_GROUPS,
  exportThemeFile,
  hexToHsv,
  hsvToHex,
  NIGHT_THEME,
  normalizeHex,
  PAPER_THEME,
  parseThemeFile,
  themeCssVars,
  TOKEN_LABELS,
  type AppearanceMode,
  type AppearancePrefs,
  type EditableTokenKey,
  type ThemeBase,
  type ThemeDefinition,
  type ThemeTokens,
  type ThemeWarning,
} from "./theme";

const MODES: readonly { value: AppearanceMode; label: string }[] = [
  { value: "system", label: "Match system" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

/** Settings › Appearance page: Mode, Light & Dark theme grids/lists, Import. */
export function AppearancePage({
  appearance,
  updateAppearance,
  openReading,
  openEditor,
}: {
  appearance: AppearancePrefs;
  updateAppearance: (next: AppearancePrefs) => void;
  openReading: () => void;
  openEditor: (draft: ThemeDefinition, isNew: boolean) => void;
}) {
  const [importError, setImportError] = useState<string>();
  const fileRef = useRef<HTMLInputElement>(null);
  const all = useMemo(() => allThemesOf(appearance), [appearance]);
  const lightThemes = all.filter((t) => t.base === "light");
  const darkThemes = all.filter((t) => t.base === "dark");

  function selectTheme(theme: ThemeDefinition) {
    updateAppearance(
      theme.base === "dark"
        ? { ...appearance, darkTheme: theme.id }
        : { ...appearance, lightTheme: theme.id },
    );
  }

  function startNew(base: ThemeBase) {
    const selectedId = base === "dark" ? appearance.darkTheme : appearance.lightTheme;
    const source = all.find((t) => t.id === selectedId) ?? (base === "dark" ? NIGHT_THEME : PAPER_THEME);
    openEditor(duplicateTheme(source, all), true);
  }

  function startDuplicate(source: ThemeDefinition) {
    openEditor(duplicateTheme(source, all), true);
  }

  async function handleImport(file: File | undefined) {
    if (!file) return;
    setImportError(undefined);
    try {
      const text = await file.text();
      const imported = parseThemeFile(text);
      const next: AppearancePrefs = {
        ...appearance,
        customThemes: [...appearance.customThemes, imported],
        lightTheme: imported.base === "light" ? imported.id : appearance.lightTheme,
        darkTheme: imported.base === "dark" ? imported.id : appearance.darkTheme,
      };
      updateAppearance(next);
    } catch (err) {
      setImportError(err instanceof Error ? err.message : "Could not read that theme file.");
    } finally {
      if (fileRef.current) fileRef.current.value = "";
    }
  }

  function renderGroup(title: string, base: ThemeBase, themes: ThemeDefinition[], selectedId: string) {
    const selected = themes.find((t) => t.id === selectedId) ?? themes[0];
    return (
      <section className="appear-group">
        <div className="tgh">
          <h3>{title}</h3>
          <button
            type="button"
            className="link-btn"
            title={`Starts as a copy of ${selected?.name ?? title}`}
            onClick={() => startNew(base)}
          >
            + New {base} theme
          </button>
        </div>
        <div className="tgrid" role="radiogroup" aria-label={title}>
          {themes.map((theme) => {
            const on = theme.id === selectedId;
            return (
              <div
                key={theme.id}
                className={on ? "tcard on" : "tcard"}
                role="radio"
                aria-checked={on}
                tabIndex={0}
                onClick={() => selectTheme(theme)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    selectTheme(theme);
                  }
                }}
              >
                <ThemeMini tokens={theme.tokens} />
                <div className="tfoot">
                  <span className="radio" aria-hidden="true" />
                  <div className="tfoot-info">
                    <strong>{theme.name}</strong>
                    <small>{theme.builtIn ? "Built in" : theme.from ? `Yours, from ${theme.from}` : "Yours"}</small>
                  </div>
                  <button
                    type="button"
                    className="link-btn tfoot-act"
                    onClick={(e) => {
                      e.stopPropagation();
                      if (theme.builtIn) startDuplicate(theme);
                      else openEditor({ ...theme, tokens: { ...theme.tokens } }, false);
                    }}
                  >
                    {theme.builtIn ? "Duplicate" : "Edit"}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      </section>
    );
  }

  return (
    <div className="appear-page">
      <div className="dbody-head">
        <div>
          <h3>Appearance</h3>
          <div className="sub">
            Choose Monday’s colours. Text size and font are under{" "}
            <button type="button" className="link-btn" onClick={openReading}>Reading</button>.
          </div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Mode</strong>
          <small>Match system uses your light theme by day and your dark theme when the system turns dark.</small>
        </div>
        <div className="seg" role="group" aria-label="Appearance mode">
          {MODES.map((m) => (
            <button
              key={m.value}
              type="button"
              aria-pressed={appearance.mode === m.value}
              onClick={() => updateAppearance({ ...appearance, mode: m.value })}
            >
              {m.label}
            </button>
          ))}
        </div>
      </div>

      {renderGroup("Light theme", "light", lightThemes, appearance.lightTheme)}
      {renderGroup("Dark theme", "dark", darkThemes, appearance.darkTheme)}

      <div className="appear-tools">
        <input
          ref={fileRef}
          type="file"
          accept=".json,application/json"
          hidden
          onChange={(e) => void handleImport(e.currentTarget.files?.[0])}
        />
        <button type="button" className="link-btn" onClick={() => fileRef.current?.click()}>
          Import a theme file
        </button>
        <span className="appear-hint">A theme is a small file. Export one from its editor to share it.</span>
      </div>
      {importError && <p className="appear-error" role="alert">{importError}</p>}
    </div>
  );
}

/** Miniature theme preview: desk bar, three transcript turns with one playing, and player bar. */
function ThemeMini({ tokens }: { tokens: ThemeTokens }) {
  return (
    <div className="tmini" style={themeCssVars(tokens) as CSSProperties} aria-hidden="true">
      <i className="tm-top" />
      <div className="tm-body">
        <div className="tm-ln" style={{ "--c": "var(--sp0)" } as CSSProperties}><b /><span style={{ width: "90%" }} /></div>
        <div className="tm-ln now" style={{ "--c": "var(--sp1)" } as CSSProperties}><b /><span style={{ width: "70%" }} /></div>
        <div className="tm-ln" style={{ "--c": "var(--sp2)" } as CSSProperties}><b /><span style={{ width: "80%" }} /></div>
      </div>
      <div className="tm-pl"><i /><span><b /></span></div>
    </div>
  );
}

/** Full-dialog Theme Editor with HSV picker, live contrast/distinctness checks, and live preview. */
export function ThemeEditorView({
  initial,
  isNew,
  allThemes,
  onSave,
  onDelete,
  onCancel,
}: {
  initial: ThemeDefinition;
  isNew: boolean;
  allThemes: readonly ThemeDefinition[];
  onSave: (theme: ThemeDefinition) => void;
  onDelete?: (id: string) => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState(initial.name);
  const [tokens, setTokens] = useState<ThemeTokens>({ ...initial.tokens });
  const [openKey, setOpenKey] = useState<EditableTokenKey | null>("ac");

  const warnings = useMemo(() => checkTheme(tokens, allThemes), [tokens, allThemes]);
  const warningsByKey = useMemo(() => {
    const map = new Map<EditableTokenKey, ThemeWarning[]>();
    for (const w of warnings) {
      const list = map.get(w.key);
      if (list) list.push(w);
      else map.set(w.key, [w]);
    }
    return map;
  }, [warnings]);

  function setToken(key: EditableTokenKey, hex: string) {
    const normalized = normalizeHex(hex);
    if (!normalized) return;
    setTokens((prev) => {
      const nextEditable = {
        bg2: prev.bg2, desk: prev.desk, side: prev.side, acs: prev.acs,
        t: prev.t, t2: prev.t2, ln: prev.ln,
        ac: prev.ac, rec: prev.rec,
        sp0: prev.sp0, sp1: prev.sp1, sp2: prev.sp2, sp3: prev.sp3, sp4: prev.sp4, sp5: prev.sp5,
        [key]: normalized,
      };
      return deriveTokens(nextEditable, initial.base);
    });
  }

  function save() {
    const trimmed = name.trim() || "Untitled theme";
    onSave({ ...initial, name: trimmed, tokens });
  }

  return (
    <div className="theme-editor">
      <div className="edh">
        <button type="button" className="link-btn" onClick={onCancel}>‹ Appearance</button>
        <h2>{isNew ? "New theme" : `Edit ${initial.name}`}</h2>
        <span className="sp" />
        <button type="button" className="link-btn" onClick={() => exportThemeFile({ ...initial, name: name.trim() || initial.name, tokens })}>
          Export file
        </button>
        <button type="button" className="btn" onClick={onCancel}>Cancel</button>
        <button type="button" className="btn primary" onClick={save}>Save theme</button>
      </div>

      <div className="ed-split">
        <div className="edc">
          <label htmlFor="theme-name-input">Name</label>
          <input
            id="theme-name-input"
            className="ed-name"
            value={name}
            onChange={(e) => setName(e.currentTarget.value)}
            placeholder="Theme name"
          />
          <div className="ed-basis">
            {initial.base === "dark" ? "Dark theme" : "Light theme"}
            {initial.from ? ` · copy of ${initial.from}` : ""}
          </div>

          {warnings.length > 0 ? (
            <div className="chk" role="status">
              <strong>
                {warnings.length} {warnings.length === 1 ? "colour needs" : "colours need"} a look
              </strong>
              {warnings.map((w, i) => (
                <div key={`${w.key}-${i}`} className="ci">
                  <span>{w.text}</span>
                  {w.fix && (
                    <button type="button" className="link-btn ci-fix" onClick={() => setToken(w.key, w.fix!)}>
                      Use <i className="sw sm" style={{ background: w.fix }} /> {w.fix.toUpperCase()}
                    </button>
                  )}
                </div>
              ))}
              <small>These are warnings. You can still save.</small>
            </div>
          ) : (
            <div className="chk good" role="status">
              <span className="chk-ok">✓ All text is readable and every speaker colour is distinct.</span>
            </div>
          )}

          {EDITOR_GROUPS.map((group) => (
            <div key={group.title} className="ed-group">
              <h3>{group.title}</h3>
              {group.rows.map(({ key, hint }) => {
                const isOpen = openKey === key;
                const rowWarnings = warningsByKey.get(key) ?? [];
                return (
                  <div key={key} className={isOpen ? "crow open" : "crow"}>
                    <button
                      type="button"
                      className="crow-btn"
                      aria-expanded={isOpen}
                      onClick={() => setOpenKey(isOpen ? null : key)}
                    >
                      <span className="sw" style={{ background: tokens[key] }} />
                      <span className="crow-lbl">
                        <strong>{TOKEN_LABELS[key]}</strong>
                        {hint && <small>{hint}</small>}
                      </span>
                      <code>{tokens[key].toUpperCase()}</code>
                    </button>
                    {rowWarnings.map((w, i) => (
                      <div key={i} className="crow-warn">⚠ {w.short}</div>
                    ))}
                    {isOpen && (
                      <ColorPicker
                        value={tokens[key]}
                        paperHex={tokens.bg2}
                        label={TOKEN_LABELS[key]}
                        onChange={(hex) => setToken(key, hex)}
                      />
                    )}
                  </div>
                );
              })}
            </div>
          ))}

          <p className="derived">
            Control borders, text on buttons and the colour for unknown voices are worked out from these.
          </p>

          {!isNew && onDelete && (
            <div className="ed-delete">
              <button type="button" className="btn danger" onClick={() => onDelete(initial.id)}>
                Delete theme
              </button>
            </div>
          )}
        </div>

        <div className="edp">
          <div className="edp-head">
            <strong>Preview</strong>
            <span className="edp-sub">· every colour in use, while a recording runs</span>
          </div>
          <div className="prevf" style={themeCssVars(tokens) as CSSProperties} data-theme={initial.base}>
            <ThemeLivePreview />
          </div>
        </div>
      </div>
    </div>
  );
}

/** Interactive HSV colour picker with 2D SV pad, hue strip, and hex field. */
function ColorPicker({
  value,
  paperHex,
  label,
  onChange,
}: {
  value: string;
  paperHex: string;
  label: string;
  onChange: (hex: string) => void;
}) {
  const [h, s, v] = hexToHsv(value);
  const [hexDraft, setHexDraft] = useState(value.toUpperCase());
  const prevValue = useRef(value);
  if (prevValue.current !== value) {
    prevValue.current = value;
    setHexDraft(value.toUpperCase());
  }

  function updateSv(e: ReactPointerEvent<HTMLDivElement>) {
    const rect = e.currentTarget.getBoundingClientRect();
    const nx = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const ny = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
    onChange(hsvToHex(h, nx, 1 - ny));
  }

  function updateHue(e: ReactPointerEvent<HTMLDivElement>) {
    const rect = e.currentTarget.getBoundingClientRect();
    const nx = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    onChange(hsvToHex(nx * 360, s, v));
  }

  const ratio = contrastRatio(value, paperHex);

  return (
    <div className="picker">
      <div
        className="sv"
        style={{ "--h": h.toFixed(0) } as CSSProperties}
        onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); updateSv(e); }}
        onPointerMove={(e) => { if (e.buttons & 1) updateSv(e); }}
      >
        <i style={{ left: `${(s * 100).toFixed(1)}%`, top: `${((1 - v) * 100).toFixed(1)}%` }} />
      </div>
      <div
        className="hue"
        onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); updateHue(e); }}
        onPointerMove={(e) => { if (e.buttons & 1) updateHue(e); }}
      >
        <i style={{ left: `${(h / 3.6).toFixed(1)}%` }} />
      </div>
      <div className="pkr">
        <input
          className="pkr-hex"
          aria-label={`${label} hex colour`}
          value={hexDraft}
          onChange={(e) => {
            const raw = e.currentTarget.value;
            setHexDraft(raw);
            const norm = normalizeHex(raw);
            if (norm) onChange(norm);
          }}
        />
        <span className="pkr-cr">
          On paper: {ratio.toFixed(1)}:1 {ratio >= 4.5 ? "✓" : ""}
        </span>
      </div>
    </div>
  );
}

const PREVIEW_LINES: readonly { sp: number; name: string; tm: string; text: string; now?: boolean }[] = [
  { sp: 0, name: "You", tm: "0:14:12", text: "Okay, let’s start with the Android beta. Where are we?" },
  { sp: 1, name: "Speaker 2", tm: "0:14:19", text: "Recording and transcription work on the emulator." },
  { sp: 2, name: "Speaker 3", tm: "0:14:31", text: "The blocker is speaker labels. On a phone they take about four minutes for an hour of audio.", now: true },
  { sp: 3, name: "Speaker 4", tm: "0:14:54", text: "For a beta, yes, if we let people read the transcript meanwhile." },
  { sp: 4, name: "Speaker 5", tm: "0:15:10", text: "Is that measured on the emulator or on a device?" },
  { sp: 5, name: "Speaker 6", tm: "0:15:19", text: "I can lend you my mid-range phone for testing." },
];

function ThemeLivePreview() {
  return (
    <div className="pv-app">
      <div className="pv-top">
        <span className="pv-brand">Monday</span>
        <span className="pv-tab on">Meetings</span>
        <span className="pv-tab">Dictation</span>
        <span className="sp" />
        <span className="status-badge"><span className="dot" /> Recording · 0:12:04</span>
      </div>
      <div className="pv-pane">
        <div className="pv-mh">
          <div>
            <h4>Roadmap sync</h4>
            <div className="pv-sub">
              <span>Today, 10:00 · 41 min</span>
              <span className="pv-link">Show in transcript</span>
            </div>
          </div>
          <span className="pv-btn">Speakers</span>
        </div>
        <div className="pv-tx">
          {PREVIEW_LINES.map((l) => (
            <div key={l.tm} className={l.now ? "pv-ln now" : "pv-ln"} style={{ "--c": `var(--sp${l.sp})` } as CSSProperties}>
              <div className="pv-meta">
                <span className="pv-nm">{l.name}</span>
                <span>{l.tm}</span>
              </div>
              <div className="pv-txt">{l.text}</div>
            </div>
          ))}
        </div>
        <div className="pv-player">
          <span className="pv-pbtn">❚❚</span>
          <span>0:14:31</span>
          <span className="pv-scrub"><i /></span>
          <span>0:41:08</span>
        </div>
      </div>
    </div>
  );
}
