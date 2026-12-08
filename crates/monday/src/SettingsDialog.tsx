import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Cloud, FileText, HardDrive, Keyboard, Lock, Mic, RefreshCw, Sparkles, Type, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Devices, NotesChoice, NotesSettings as NotesPreferences, Overview, SettingChange, ShortcutName, ShortcutSetting } from "./bindings";
import { canAutoWriteNotes } from "./notes";
import { readingOption, readingOptions, type ReadingKey, type ReadingPrefs } from "./reading";
import { Confirm } from "./Confirm";
import { TemplateEditor, TemplateList, TemplateSelect, type EditedTemplate } from "./Templates";

type Run = (request: Promise<unknown>) => void;
export type SettingsTab = "recording" | "notes" | "templates" | "reading" | "shortcuts" | "storage";

type NavItem = { id: SettingsTab; label: string; icon: ReactNode; desktopOnly?: boolean };
/** Where the person is going when they leave the template editor. */
type Leave = { kind: "editor" } | { kind: "dialog" } | { kind: "tab"; tab: SettingsTab };

const navItems: readonly NavItem[] = [
  { id: "recording", label: "Recording", icon: <Mic size={16} aria-hidden="true" /> },
  { id: "notes", label: "Meeting notes", icon: <Sparkles size={16} aria-hidden="true" /> },
  { id: "templates", label: "Templates", icon: <FileText size={16} aria-hidden="true" /> },
  { id: "reading", label: "Reading", icon: <Type size={16} aria-hidden="true" /> },
  { id: "shortcuts", label: "Shortcuts", icon: <Keyboard size={16} aria-hidden="true" />, desktopOnly: true },
  { id: "storage", label: "Storage", icon: <HardDrive size={16} aria-hidden="true" />, desktopOnly: true },
];

export function SettingsDialog({ open, setOpen, tab, setTab, overview, reading, updateReading, run }: {
  open: boolean;
  setOpen: (open: boolean) => void;
  tab: SettingsTab;
  setTab: (tab: SettingsTab) => void;
  overview: Overview;
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
  run: Run;
}) {
  const [editing, setEditing] = useState<EditedTemplate>();
  const [edited, setEdited] = useState<EditedTemplate>();
  const [dirty, setDirty] = useState(false);
  const [pendingNav, setPendingNav] = useState<Leave>();

  function edit(template: EditedTemplate) {
    setEditing(template);
    setEdited(template);
    setDirty(false);
  }

  function applyLeave(target: Leave) {
    setEditing(undefined);
    setDirty(false);
    setPendingNav(undefined);
    if (target.kind === "dialog") {
      setEdited(undefined);
      setOpen(false);
    } else if (target.kind === "tab") {
      setTab(target.tab);
    }
  }

  function requestLeave(target: Leave) {
    if (editing !== undefined && dirty) setPendingNav(target);
    else applyLeave(target);
  }

  const visibleNav = navItems.filter((item) => !(overview.settings.mobile && item.desktopOnly));
  const activeTab: SettingsTab = visibleNav.some((item) => item.id === tab) ? tab : "notes";

  return (
    <Dialog open={open} onOpenChange={(wanted) => wanted ? setOpen(true) : requestLeave({ kind: "dialog" })}>
      <DialogBackdrop className="backdrop" />
      <DialogContent className="dialog settings" data-agent-hidden="">
        <nav className="dnav" aria-label="Settings sections">
          <DialogTitle>Settings</DialogTitle>
          {visibleNav.map((item) => (
            <button key={item.id} type="button"
              aria-current={activeTab === item.id ? "page" : undefined}
              onClick={() => requestLeave({ kind: "tab", tab: item.id })}>
              {item.icon}
              {item.label}
            </button>
          ))}
        </nav>

        <div className="dbody">
          {open && (
            editing !== undefined && activeTab === "templates" ? (
              <TemplateEditor template={editing} setDirty={setDirty}
                close={() => applyLeave({ kind: "editor" })}
                cancel={() => requestLeave({ kind: "editor" })} />
            ) : (
              <SettingsPage
                tab={activeTab}
                overview={overview}
                reading={reading}
                updateReading={updateReading}
                run={run}
                edit={edit}
                edited={edited}
              />
            )
          )}
        </div>

        <DialogClose className="icon-btn dialog-close" aria-label="Close"><X size={16} aria-hidden="true" /></DialogClose>

        <Confirm open={pendingNav !== undefined} setOpen={(isOpen) => { if (!isOpen) setPendingNav(undefined); }}
          title="Discard your changes?" action="Discard changes"
          confirm={() => { if (pendingNav) applyLeave(pendingNav); }}>
          The template keeps its last saved text.
        </Confirm>
      </DialogContent>
    </Dialog>
  );
}

function SettingsPage({ tab, overview, reading, updateReading, run, edit, edited }: {
  tab: SettingsTab;
  overview: Overview;
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
  run: Run;
  edit: (template: EditedTemplate) => void;
  edited: EditedTemplate | undefined;
}) {
  const { settings, recording } = overview;
  const change = (c: SettingChange) => run(api.changeSetting(c));

  if (tab === "recording") {
    return <RecordingPage settings={settings} recording={recording !== null} change={change} run={run} />;
  }
  if (tab === "notes") {
    return <NotesPage settings={settings.notes} mobile={settings.mobile} change={change} />;
  }
  if (tab === "templates") {
    return (
      <>
        <div className="dbody-head">
          <div>
            <h3>Templates</h3>
            <div className="sub">Prompts used to write summaries, decisions and action items.</div>
          </div>
        </div>
        <TemplateList settings={settings.notes} edit={edit} focus={edited}
          choose={(template) => change({ kind: "notesTemplate", template })} />
      </>
    );
  }
  if (tab === "reading") {
    return <ReadingPage reading={reading} updateReading={updateReading} />;
  }
  if (tab === "shortcuts") {
    return <ShortcutsPage settings={settings} change={change} run={run} />;
  }
  return <StoragePage settings={settings} change={change} run={run} />;
}

function RecordingPage({ settings, recording, change, run }: {
  settings: Overview["settings"];
  recording: boolean;
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const [devices, setDevices] = useState<Devices>();
  const [gpuProblem, setGpuProblem] = useState<string | null>(null);
  const refresh = () => run(api.devices().then(setDevices));

  useEffect(() => { refresh(); }, []);
  useEffect(() => {
    if (settings.gpu) run(api.gpuProblem().then(setGpuProblem));
  }, [settings.gpu, run]);

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Recording</h3>
          <div className="sub">Audio devices and on-device speech processing.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Microphone</strong>
          <small>Recorded as “You”.</small>
        </div>
        <DeviceSelect label="Microphone" chosen={settings.mic} names={devices?.inputs ?? []}
          choose={(device) => change({ kind: "mic", device })} />
      </div>

      {!settings.mobile && (
        <div className="field">
          <div>
            <strong>System audio output</strong>
            <small>Monday records what plays here, and plays meeting audio here.</small>
          </div>
          <DeviceSelect label="Output" chosen={settings.output} names={devices?.outputs ?? []}
            choose={(device) => change({ kind: "output", device })} />
        </div>
      )}

      <div className="field">
        <div>
          <strong>Connected devices</strong>
          <small>{recording ? "Device changes apply to the next recording." : "Reload if you plugged in a headset or mic."}</small>
        </div>
        <button type="button" className="btn" onClick={refresh}>
          <RefreshCw size={14} aria-hidden="true" /> Refresh devices
        </button>
      </div>

      {settings.gpuSupported && (
        <div className="field">
          <div>
            <strong>Speech processing</strong>
            <small>The graphics card frees up the processor but is rarely faster. Applies to the next recording.</small>
            {settings.gpu && gpuProblem !== null && <p className="setting-problem">The CPU will be used: {gpuProblem}</p>}
          </div>
          <select aria-label="Speech processing" value={settings.gpu ? "gpu" : "cpu"}
            onChange={({ currentTarget }) => change({ kind: "gpu", on: currentTarget.value === "gpu" })}>
            <option value="cpu">Processor (CPU)</option>
            <option value="gpu">Graphics card (GPU)</option>
          </select>
        </div>
      )}

      <div className="field">
        <div>
          <strong>Start and stop sounds</strong>
          <small>A short chime before a recording starts and after it stops, so the recording leaves it out.</small>
        </div>
        <button type="button" className="toggle" role="switch"
          aria-label="Start and stop sounds"
          aria-checked={settings.chimes}
          onClick={() => change({ kind: "chimes", on: !settings.chimes })} />
      </div>

      <div className="field">
        <div>
          <strong>Recording reminder</strong>
          <small>When a recording starts, remind you to let people know.</small>
        </div>
        <button type="button" className="toggle" role="switch"
          aria-label="Recording reminder"
          aria-checked={settings.consentReminder}
          onClick={() => change({ kind: "consentReminder", on: !settings.consentReminder })} />
      </div>
    </>
  );
}

function NotesPage({ settings, mobile, change }: {
  settings: NotesPreferences;
  mobile: boolean;
  change: (change: SettingChange) => void;
}) {
  const autoNotes = canAutoWriteNotes(settings);
  // `recipient` is for the chosen provider, so it says nothing about Ollama while another is chosen.
  const ollamaRecipient = settings.choice === "ollama" ? settings.recipient : null;
  const ollamaDestination = settings.ollamaUrl === null
    ? undefined
    : ollamaRecipient !== null
      ? <><Cloud size={13} aria-hidden="true" /> Transcript is sent to {ollamaRecipient}</>
      : mobile && settings.choice !== "ollama"
        ? undefined
        : <><Lock size={13} aria-hidden="true" /> Transcript stays on this device</>;

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Meeting notes</h3>
          <div className="sub">Who writes the summary, decisions and action items.</div>
        </div>
      </div>

      <div className="choices" role="radiogroup" aria-label="Notes provider">
        <ProviderChoice choice="ollama" settings={settings} change={change} name="Ollama"
          destination={ollamaDestination}
          detail={mobile || ollamaRecipient !== null ? "Connects to an Ollama server" : "Runs a local model"}>
          {settings.choice === "ollama" && <OllamaModelPicker settings={settings} mobile={mobile} change={change} />}
        </ProviderChoice>

        {!mobile && (
          <ProviderChoice choice="claude" settings={settings} change={change} name="Claude"
            destination={<><Cloud size={13} aria-hidden="true" /> Transcript is sent to Anthropic</>}
            detail="Uses your Claude subscription · Audio is never sent" />
        )}

        {!mobile && (
          <ProviderChoice choice="codex" settings={settings} change={change} name="Codex"
            destination={<><Cloud size={13} aria-hidden="true" /> Transcript is sent to OpenAI</>}
            detail="Uses your ChatGPT subscription · Audio is never sent" />
        )}

        <ProviderChoice choice="off" settings={settings} change={change} name="Off"
          detail="Don’t write meeting notes. Everything stays on this device." />
      </div>

      <div className="field" style={{ marginTop: 14 }}>
        <div>
          <strong>Write notes automatically</strong>
          <small>Uses Ollama on this device when a recording stops. Cloud providers always ask before sending.</small>
        </div>
        <button type="button" className="toggle" role="switch"
          aria-label="Write notes automatically"
          aria-checked={autoNotes && settings.autoNotes}
          disabled={!autoNotes}
          onClick={() => change({ kind: "autoNotes", on: !settings.autoNotes })} />
      </div>

      <div className="field">
        <div>
          <strong>Default template</strong>
          <small>You can change it per meeting.</small>
        </div>
        <TemplateSelect label="Default template" settings={settings} value={settings.template}
          choose={(template) => change({ kind: "notesTemplate", template })} />
      </div>
    </>
  );
}

/** One notes provider. The label holds only the radio and its text; `children` are its own controls. */
function ProviderChoice({ choice, settings, change, name, destination, detail, children }: {
  choice: NotesChoice;
  settings: NotesPreferences;
  change: (change: SettingChange) => void;
  name: string;
  destination?: ReactNode;
  detail: string;
  children?: ReactNode;
}) {
  const on = settings.choice === choice;
  return (
    <div className={on ? "choice on" : "choice"}>
      <label className="choice-head">
        <input type="radio" name="notes-provider" value={choice} checked={on}
          onChange={() => change({ kind: "notes", choice })} />
        <span className="radio" aria-hidden="true" />
        <span>
          <strong>{name}</strong>
          {destination !== undefined && <span className="dest">{destination}</span>}
          <small>{detail}</small>
        </span>
      </label>
      {children}
    </div>
  );
}

const DEFAULT_OLLAMA_URL = "http://localhost:11434";

function normalizeOllamaUrl(raw: string, mobile: boolean): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return mobile ? null : DEFAULT_OLLAMA_URL;
  return trimmed.includes("://") ? trimmed : `http://${trimmed}`;
}

function OllamaModelPicker({ settings, mobile, change }: {
  settings: NotesPreferences;
  mobile: boolean;
  change: (change: SettingChange) => void;
}) {
  const savedUrl = settings.ollamaUrl;
  const [url, setUrl] = useState(savedUrl ?? "");
  useEffect(() => setUrl(savedUrl ?? ""), [savedUrl]);

  const [result, setResult] = useState<{ models: string[] } | { error: string }>();
  const [refresh, setRefresh] = useState(0);

  useEffect(() => {
    if (savedUrl === null) {
      setResult(undefined);
      return;
    }
    let current = true;
    setResult(undefined);
    api.ollamaModels().then(
      (models) => { if (current) setResult({ models }); },
      (error: unknown) => { if (current) setResult({ error: String(error) }); },
    );
    return () => { current = false; };
  }, [savedUrl, refresh]);

  const trimmedUrl = url.trim();
  const normalizedUrl = normalizeOllamaUrl(url, mobile);
  const urlDirty = normalizedUrl !== savedUrl;
  const loading = savedUrl !== null && result === undefined;

  function commitUrl() {
    if (urlDirty) change({ kind: "ollamaUrl", url: trimmedUrl });
  }

  function submit() {
    if (urlDirty) change({ kind: "ollamaUrl", url: trimmedUrl });
    else if (savedUrl !== null) setRefresh((count) => count + 1);
  }

  const connected = savedUrl !== null && result !== undefined && "models" in result;
  const models = connected ? result.models : [];
  const chosen = settings.ollamaModel;
  const showModelPicker = connected && models.length > 0;
  const buttonLabel = urlDirty
    ? (normalizedUrl === null ? "Clear" : "Connect")
    : (savedUrl === null ? "Connect" : "Refresh");
  const buttonDisabled = !urlDirty && (savedUrl === null || loading);

  return (
    <>
      <form className="choice-extra ollama-url-form" onSubmit={(event) => { event.preventDefault(); submit(); }}>
        <input
          type="text"
          inputMode="url"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          aria-label="Ollama server URL"
          placeholder={mobile ? "http://192.168.1.10:11434" : DEFAULT_OLLAMA_URL}
          value={url}
          onChange={({ currentTarget }) => setUrl(currentTarget.value)}
          onBlur={(event) => {
            if (!event.currentTarget.form?.contains(event.relatedTarget as Node | null)) {
              commitUrl();
            }
          }}
        />
        <button type="submit" className="btn" disabled={buttonDisabled}>
          <RefreshCw size={13} aria-hidden="true" /> {buttonLabel}
        </button>
      </form>
      {showModelPicker && (
        <div className="choice-extra">
          <select aria-label="Ollama model" value={chosen ?? ""}
            onChange={({ currentTarget }) => change({ kind: "ollamaModel", model: currentTarget.value })}>
            <option value="" disabled>Choose an Ollama model</option>
            {models.map((model) => <option key={model} value={model}>{model}</option>)}
            {chosen !== null && !models.includes(chosen) && <option value={chosen}>{chosen}</option>}
          </select>
        </div>
      )}
      {savedUrl === null && (
        <small className="choice-extra">Enter the address of an Ollama server to load its models.</small>
      )}
      {loading && <small className="choice-extra">Looking for Ollama models…</small>}
      {savedUrl !== null && result && "error" in result && (
        <p className="setting-problem choice-extra" role="alert">{result.error}</p>
      )}
      {connected && models.length === 0 && (
        <small className="choice-extra">Ollama has no models. Install one with <code>ollama pull</code>, then refresh.</small>
      )}
    </>
  );
}

/** The Reading page's fields, in order. Each is a row of buttons over `readingOptions`. */
const readingFields: readonly { key: ReadingKey; title: string; hint: string }[] = [
  { key: "theme", title: "Theme", hint: "Warm paper in light mode, low-glare charcoal in dark." },
  { key: "font", title: "Font", hint: "Used for transcripts and meeting notes." },
  { key: "textSize", title: "Text size", hint: "Applies to transcripts and notes." },
  { key: "lineSpacing", title: "Line spacing", hint: "Space between lines in a turn." },
  { key: "lineWidth", title: "Line width", hint: "Shorter lines are easier to track across." },
];

function ReadingPage({ reading, updateReading }: {
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
}) {
  const label = (key: ReadingKey) => readingOption(key, reading[key])?.label;
  return (
    <div className="reading-fields">
      <div className="dbody-head">
        <div>
          <h3>Reading</h3>
          <div className="sub">Adjust how transcripts and meeting notes appear on screen.</div>
        </div>
      </div>

      <div className="rpreview">
        <div className="rpreview-lbl">
          <span>Preview</span>
          <span>
            {label("font")} · {label("textSize")} · {label("lineSpacing")} · {label("lineWidth")} width
          </span>
        </div>
        <div className="rpreview-col">
          <div className="rpreview-who">Priya <span>05:26</span></div>
          <p>
            Before we start: the sync engine work slipped by about two weeks. I want that on the table early so we plan around it, rather than discovering it in March.
          </p>
        </div>
      </div>

      {readingFields.map(({ key, title, hint }) => (
        <div key={key} className="field">
          <div>
            <strong>{title}</strong>
            <small>{hint}</small>
          </div>
          <div className="seg" role="group" aria-label={title}>
            {readingOptions[key].map((option) => (
              <button key={option.value} type="button" aria-pressed={reading[key] === option.value}
                style={key === "font" && "css" in option ? { fontFamily: option.css } : undefined}
                onClick={() => updateReading({ [key]: option.value })}>
                {option.label}
              </button>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}

const modifierKeys = new Set(["Control", "Alt", "Shift", "Meta", "AltGraph"]);

/**
 * At most one shortcut is captured at a time. The page owns that capture, so
 * moving it from one shortcut to the other does not cancel the new one. It is
 * cancelled by Escape, by leaving the window, or by leaving the page.
 */
function ShortcutsPage({ settings, change, run }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const capturing: ShortcutName | null = settings.record.capturing ? "record" : settings.pause.capturing ? "pause" : null;
  const [problem, setProblem] = useState<string>();

  useEffect(() => {
    setProblem(undefined);
    if (capturing === null) return;
    const which = capturing;
    const cancel = () => run(api.captureShortcut(null));
    function press(event: KeyboardEvent) {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === "Escape") return cancel();
      if (modifierKeys.has(event.key)) return;
      const held = { control: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, platform: event.metaKey };
      api.recordShortcut(which, held, event.code).catch((error: unknown) => setProblem(String(error)));
    }
    window.addEventListener("keydown", press, true);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", press, true);
      window.removeEventListener("blur", cancel);
    };
  }, [capturing, run]);

  const captured = useRef(capturing);
  useEffect(() => { captured.current = capturing; }, [capturing]);
  useEffect(() => () => { if (captured.current !== null) run(api.captureShortcut(null)); }, [run]);

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Shortcuts</h3>
          <div className="sub">Control recording even while Monday is in the background.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Recording shortcut</strong>
          <small>Starts and stops recording from any app.</small>
        </div>
        <ShortcutControl which="record" name="recording" setting={settings.record} own={settings.ownShortcuts}
          command="toggle" problem={capturing === "record" ? problem : undefined} run={run} change={change} />
      </div>

      <div className="field">
        <div>
          <strong>Pause shortcut</strong>
          <small>Pauses and resumes a recording. Nothing is recorded while paused.</small>
        </div>
        <ShortcutControl which="pause" name="pause" setting={settings.pause} own={settings.ownShortcuts}
          command="pause" problem={capturing === "pause" ? problem : undefined} run={run} change={change} />
      </div>
    </>
  );
}

function StoragePage({ settings, change, run }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
  run: Run;
}) {
  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Storage</h3>
          <div className="sub">Where meetings and automatic Markdown exports live.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Save meetings as Markdown</strong>
          <small>Each meeting is saved in this folder once it is ready, such as an Obsidian vault.</small>
          <p className="setting-value" style={{ marginTop: 6 }}>{settings.exportFolder ?? "Off"}</p>
        </div>
        <div className="field-ctl">
          <button type="button" className="btn" onClick={() => run(api.chooseExportFolder())}>Choose folder…</button>
          {settings.exportFolder !== null && (
            <button type="button" className="btn ghost" onClick={() => change({ kind: "exportOff" })}>Turn off</button>
          )}
        </div>
      </div>

      <div className="storage-note">
        <Lock size={16} aria-hidden="true" style={{ marginTop: 2 }} />
        <span>
          Audio recordings, transcripts, and speech models stay in Monday’s local data folder on this device. Nothing leaves the machine unless you explicitly send a transcript to a cloud notes provider.
        </span>
      </div>
    </>
  );
}

/** A chosen device that is unplugged stays chosen. */
function DeviceSelect({ label, chosen, names, choose }: {
  label: string;
  chosen: string | null;
  names: readonly string[];
  choose: (device: string | null) => void;
}) {
  return (
    <select aria-label={label} value={chosen ?? ""} onChange={({ currentTarget }) => choose(currentTarget.value || null)}>
      <option value="">System default</option>
      {names.map((name) => <option key={name} value={name}>{name}</option>)}
      {chosen !== null && !names.includes(chosen) && <option value={chosen}>{chosen} (not connected)</option>}
    </select>
  );
}

/** One shortcut: its keys, and a button that captures new ones while `ShortcutsPage` listens. */
function ShortcutControl({ which, name, setting, own, command, problem, run, change }: {
  which: ShortcutName;
  /** Names the shortcut in its buttons' labels. */
  name: string;
  setting: ShortcutSetting;
  own: boolean;
  command: string;
  /** Why the keys pressed while capturing were refused. */
  problem: string | undefined;
  run: Run;
  change: (change: SettingChange) => void;
}) {
  const { capturing } = setting;

  if (!own) {
    return (
      <small style={{ maxWidth: 280 }}>
        Wayland gives shortcuts to your desktop. Bind a key there to <code>monday {command}</code>, such as {setting.defaultKeys}.
      </small>
    );
  }

  return (
    <div>
      <div className="field-ctl">
        {capturing ? <span className="setting-value">Press new shortcut… (Esc to cancel)</span> : <kbd>{setting.keys}</kbd>}
        <button type="button" className="btn" aria-label={`${capturing ? "Cancel" : "Change"} ${name} shortcut`}
          onClick={() => run(api.captureShortcut(capturing ? null : which))}>
          {capturing ? "Cancel" : "Change"}
        </button>
        {!capturing && setting.keys !== setting.defaultKeys && (
          <button type="button" className="btn ghost" onClick={() => change({ kind: "defaultShortcut", which })}>
            Use {setting.defaultKeys}
          </button>
        )}
      </div>
      {(capturing ? problem : setting.error) && (
        <p className="setting-problem">{capturing ? problem : setting.error}</p>
      )}
    </div>
  );
}
