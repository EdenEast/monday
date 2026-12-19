import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Combobox, ComboboxContent, ComboboxEmpty, ComboboxInput, ComboboxList, ComboboxTrigger } from "@ui-sdk/react/combobox";
import { AudioLines, BookA, BookOpen, Boxes, Calendar, ChevronDown, ChevronLeft, ChevronRight, Cloud, Download, FileText, HardDrive, Keyboard, Lock, Mic, Play, Square, RefreshCw, Search, Sparkles, Sun, Type, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, on } from "./api";
import { AppearancePage } from "./Appearance";
import { CalendarPage } from "./CalendarSettings";
import { ObsidianPage } from "./ObsidianSettings";
import type { CleanupModel, CleanupStyle, Devices, MicReading, NotesChoice, NotesSettings as NotesPreferences, Overview, Pack, PasteApp, PasteWith, SettingChange, ShortcutName, ShortcutSetting, ShortcutsMode } from "./bindings";
import { canAutoWriteNotes } from "./notes";
import { readingOption, readingOptions, type ReadingKey, type ReadingPrefs } from "./reading";
import { Confirm } from "./Confirm";
import { DictationStrip } from "./Dictation";
import { RecordingStrip } from "./Recording";
import { useShell, useSwipe } from "./shell";
import { TemplateEditor, TemplateList, TemplateSelect, type EditedTemplate } from "./Templates";
import { keyLabel, fileSize, percent } from "./text";
import type { AppearancePrefs } from "./theme";
import { WordsPage } from "./Words";

type Run = (request: Promise<unknown>) => void;
export type SettingsTab = "recording" | "calendar" | "obsidian" | "models" | "dictation" | "words" | "notes" | "templates" | "appearance" | "reading" | "shortcuts" | "storage";

type NavItem = {
  id: SettingsTab;
  label: string;
  icon: ReactNode;
  desktopOnly?: boolean;
  /** The options on the page, for search to find. */
  options: readonly string[];
};
/** Where the person is going when they leave a page with unsaved changes. `list` is a phone's list of categories. */
type Leave = { kind: "editor" } | { kind: "dialog" } | { kind: "list" } | { kind: "tab"; tab: SettingsTab };

const navGroups: readonly { title: string; items: readonly NavItem[] }[] = [
  {
    title: "Personal",
    items: [
      { id: "appearance", label: "Appearance", icon: <Sun size={16} aria-hidden="true" />,
        options: ["Theme", "Light", "Dark", "Match system", "Colour scheme", "Colour speaker names"] },
      { id: "reading", label: "Reading", icon: <Type size={16} aria-hidden="true" />,
        options: ["Font", "OpenDyslexic", "Atkinson", "Text size", "Line spacing", "Line width"] },
    ],
  },
  {
    title: "Capture & notes",
    items: [
      { id: "recording", label: "Recording", icon: <Mic size={16} aria-hidden="true" />,
        options: ["Microphone", "Test microphone", "System audio output", "Speech processing", "Graphics card (GPU)", "Start and stop sounds", "Recording reminder"] },
      { id: "dictation", label: "Dictation", icon: <AudioLines size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Clean up dictations", "Cleanup model", "Style", "Command mode", "Paste key", "Paste key per app", "Add a space", "Press Enter after pasting", "Show the overlay", "Record dictation in meetings", "Keep the speech model loaded"] },
      { id: "notes", label: "Meeting notes", icon: <Sparkles size={16} aria-hidden="true" />,
        options: ["Notes provider", "Ollama", "Anthropic", "OpenAI", "Write notes automatically", "Default template"] },
    ],
  },
  {
    title: "Connections",
    items: [
      { id: "calendar", label: "Calendar", icon: <Calendar size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Calendar file (.ics)", "Refresh"] },
      { id: "obsidian", label: "Obsidian", icon: <BookOpen size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Vault", "Folder", "Note name", "Template", "Include the transcript"] },
    ],
  },
  {
    title: "Tools",
    items: [
      { id: "models", label: "Models", icon: <Boxes size={16} aria-hidden="true" />,
        options: ["Speech model", "Parakeet", "Cohere Transcribe", "Whisper", "Moonshine", "Language", "Cleanup model", "Download"] },
      { id: "words", label: "Words", icon: <BookA size={16} aria-hidden="true" />,
        options: ["Names and spelling", "Replace words", "Snippets"] },
      { id: "templates", label: "Templates", icon: <FileText size={16} aria-hidden="true" />,
        options: ["Notes prompts", "New template"] },
      { id: "shortcuts", label: "Shortcuts", icon: <Keyboard size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Recording shortcut", "Pause shortcut", "Dictate", "Paste last dictation", "Command", "Cancel dictation"] },
      { id: "storage", label: "Storage", icon: <HardDrive size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Save meetings as Markdown", "Export folder", "Where meetings are kept"] },
    ],
  },
];

/** The pages a search finds, with the options that match. Every word must start a word of the page or option. */
function findPages(query: string, mobile: boolean) {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const matches = (text: string) => {
    const said = text.toLowerCase().split(/[^\p{L}\p{N}]+/u);
    return words.every((word) => said.some((part) => part.startsWith(word)));
  };
  return navGroups.flatMap(({ title, items }) => {
    const found = items.filter(({ desktopOnly }) => !(mobile && desktopOnly)).flatMap((item) => {
      if (words.length === 0) return [{ item, options: [] }];
      const options = item.options.filter(matches);
      return options.length > 0 || matches(item.label) ? [{ item, options }] : [];
    });
    return found.length > 0 ? [{ title, found }] : [];
  });
}

/**
 * Settings: search and categories on the left, the category's options on the
 * right. On a phone each category opens its own page, with a way back.
 */
export function SettingsDialog({ open, setOpen, tab, setTab, overview, appearance, updateAppearance, reading, updateReading, run }: {
  open: boolean;
  setOpen: (open: boolean) => void;
  /** `null` is the list of categories on a phone, and the first one elsewhere. */
  tab: SettingsTab | null;
  setTab: (tab: SettingsTab | null) => void;
  overview: Overview;
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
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
    } else if (target.kind === "list") {
      setTab(null);
    }
  }

  function requestLeave(target: Leave) {
    if (editing !== undefined && dirty) setPendingNav(target);
    else applyLeave(target);
  }

  const { layout } = useShell();
  const phone = layout === "phone";
  const { mobile } = overview.settings;
  const [query, setQuery] = useState("");
  const pages = findPages(query, mobile);
  const allPages = findPages("", mobile).flatMap(({ found }) => found.map(({ item }) => item));
  const page = allPages.find((item) => item.id === tab) ?? (phone ? undefined : allPages[0]);
  const activeTab = page?.id;

  const dialog = useRef<HTMLDivElement>(null);
  const backButton = useRef<HTMLButtonElement>(null);
  /** The category's button, the way back to the list, or the dialog itself, which shows no focus ring. */
  function focusTarget(tab: SettingsTab | undefined) {
    if (phone && tab) return backButton.current;
    return dialog.current?.querySelector<HTMLElement>(`[data-page="${tab}"]`) ?? dialog.current;
  }
  const was = useRef<{ open: boolean; tab: SettingsTab | undefined }>({ open: false, tab: undefined });
  useEffect(() => {
    // Going back to a phone's list lands on the category just left.
    if (was.current.open && open) focusTarget(activeTab ?? (phone ? undefined : was.current.tab))?.focus();
    if (was.current.open && open && phone && !activeTab && was.current.tab) {
      dialog.current?.querySelector<HTMLElement>(`[data-page="${was.current.tab}"]`)?.focus();
    }
    was.current = { open, tab: activeTab };
    if (!open) setQuery("");
  }, [open, activeTab]);
  // Turning a phone or resizing can take away the control that had focus.
  useEffect(() => {
    const focused = document.activeElement;
    if (open && !(dialog.current?.contains(focused) && focused?.checkVisibility())) focusTarget(activeTab)?.focus();
  }, [layout]);

  const backToList = () => requestLeave({ kind: "list" });
  const swipe = useSwipe(phone && page !== undefined && editing === undefined, (direction) => {
    if (direction === "right") backToList();
  });

  return (
    <Dialog open={open} onOpenChange={(wanted, details) => {
      if (wanted) return setOpen(true);
      // On a phone, Escape and Back go one step at a time.
      if (phone && page && details.reason === "escape-key") {
        return requestLeave({ kind: editing ? "editor" : "list" });
      }
      requestLeave({ kind: "dialog" });
    }}>
      <DialogBackdrop className="backdrop" />
      <DialogContent ref={dialog} initialFocus={() => phone ? dialog.current : focusTarget(activeTab)} tabIndex={-1}
        className="dialog settings" data-agent-hidden=""
        data-phone={phone ? (page ? "page" : "list") : undefined}>
        {/* A phone's Settings cover the recording, so it comes along. */}
        {phone && overview.recording && (
          <RecordingStrip overview={overview} recording={overview.recording} run={run} />
        )}
        {phone && overview.dictating && <DictationStrip live={overview.dictating} run={run} />}
        <nav className="dnav" aria-label="Settings sections" hidden={phone && page !== undefined}>
          <DialogTitle>Settings</DialogTitle>
          <label className="search">
            <Search size={15} aria-hidden="true" />
            <input aria-label="Search settings" placeholder="Search settings…" value={query}
              onChange={({ currentTarget }) => setQuery(currentTarget.value)}
              onKeyDown={(event) => {
                if (event.key !== "Escape" || !query) return;
                event.preventDefault();
                event.stopPropagation();
                setQuery("");
              }} />
          </label>
          {pages.map(({ title, found }) => (
            <div key={title} className="dnav-group" role="group" aria-label={title}>
              <span className="group" aria-hidden="true">{title}</span>
              {found.map(({ item, options }) => (
                <button key={item.id} type="button" data-page={item.id} aria-label={item.label}
                  aria-current={activeTab === item.id ? "page" : undefined}
                  onClick={() => requestLeave({ kind: "tab", tab: item.id })}>
                  {item.icon}
                  <span>{item.label}{options.length > 0 && <small>{options.slice(0, 3).join(", ")}</small>}</span>
                  {phone && <ChevronRight size={16} aria-hidden="true" />}
                </button>
              ))}
            </div>
          ))}
          {pages.length === 0 && <p className="no-results">No settings match “{query.trim()}”.</p>}
        </nav>

        {page && (
          <div className="dpage" {...swipe}>
            <div className="dpage-head">
              {phone ? (
                <button ref={backButton} type="button" className="btn ghost back-settings" aria-label="Back to all settings" onClick={backToList}>
                  <ChevronLeft size={18} aria-hidden="true" /> Settings
                </button>
              ) : (
                <span className="dpage-crumb">Settings</span>
              )}
            </div>
            <div className="dbody" key={activeTab}>
              {open && (
                editing !== undefined && page.id === "templates" ? (
                  <TemplateEditor template={editing} setDirty={setDirty}
                    close={() => applyLeave({ kind: "editor" })}
                    cancel={() => requestLeave({ kind: "editor" })} />
                ) : (
                  <SettingsPage
                    tab={page.id}
                    overview={overview}
                    appearance={appearance}
                    updateAppearance={updateAppearance}
                    reading={reading}
                    updateReading={updateReading}
                    run={run}
                    edit={edit}
                    edited={edited}
                    openTab={(to) => requestLeave({ kind: "tab", tab: to })}
                  />
                )
              )}
            </div>
          </div>
        )}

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

function SettingsPage({ tab, overview, appearance, updateAppearance, reading, updateReading, run, edit, edited, openTab }: {
  tab: SettingsTab;
  overview: Overview;
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
  run: Run;
  edit: (template: EditedTemplate) => void;
  edited: EditedTemplate | undefined;
  openTab: (tab: SettingsTab) => void;
}) {
  const { settings, recording } = overview;
  const change = (c: SettingChange) => run(api.changeSetting(c));

  if (tab === "recording") {
    return <RecordingPage settings={settings} recording={recording !== null} change={change} run={run} />;
  }
  if (tab === "calendar") {
    return <CalendarPage settings={settings} change={change} run={run} />;
  }
  if (tab === "obsidian") {
    return <ObsidianPage settings={settings} change={change} />;
  }
  if (tab === "models") {
    return <ModelsPage settings={settings} models={overview.models} change={change} run={run} />;
  }
  if (tab === "dictation") {
    return <DictationPage settings={settings} models={overview.models} change={change} openModels={() => openTab("models")} />;
  }
  if (tab === "words") {
    return <WordsPage />;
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
  if (tab === "appearance") {
    return (
      <AppearancePage
        appearance={appearance}
        updateAppearance={updateAppearance}
        openReading={() => openTab("reading")}
      />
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

/** Numbers mic test starts across every opening of Settings, so the app
 * can refuse an old start that arrives after a newer one. */
let micTestStarts = 0;

type MicTestState =
  | { kind: "off" }
  | { kind: "opening" }
  | { kind: "on"; device: string; reading?: MicReading }
  | { kind: "failed"; problem: string };

/**
 * Opens the chosen microphone and shows what Monday receives from it. On
 * desktop it runs beside a recording, to check a mic before switching to it.
 * Android may silence one of two captures, so there it waits for the recording.
 */
function MicTest({ mic, recording, mobile }: { mic: string | null; recording: boolean; mobile: boolean }) {
  const [test, setTest] = useState<MicTestState>({ kind: "off" });
  const [canPlay, setCanPlay] = useState(false);
  const live = test.kind === "on" || test.kind === "opening";
  // The start this window wants, if any. A start that answers after a
  // stop closes its own test, which the app ignores if a newer one (from
  // here or a reopened Settings) has replaced it.
  const wanted = useRef<number | undefined>(undefined);
  const release = () => {
    if (wanted.current !== undefined) void api.stopMicTest(wanted.current);
    wanted.current = undefined;
  };

  const start = () => {
    const id = ++micTestStarts;
    wanted.current = id;
    setCanPlay(false);
    setTest({ kind: "opening" });
    api.startMicTest(id).then(
      (device) => {
        if (wanted.current !== id) return void api.stopMicTest(id);
        setTest({ kind: "on", device });
      },
      (problem: unknown) => {
        if (wanted.current === id) setTest({ kind: "failed", problem: String(problem) });
      },
    );
  };
  const stop = () => { release(); setTest({ kind: "off" }); };
  const play = () => {
    const id = wanted.current;
    if (id === undefined) return;
    // The app stops the test itself before playing.
    wanted.current = undefined;
    setTest({ kind: "off" });
    // A test started meanwhile owns the display.
    api.playMicTest(id).then(
      () => { if (wanted.current === undefined) setCanPlay(false); },
      (problem: unknown) => {
        if (wanted.current === undefined) setTest({ kind: "failed", problem: String(problem) });
      },
    );
  };

  useEffect(() => {
    const listening = on("mic-test", (reading) => {
      if (reading.heard > 0) setCanPlay(true);
      setTest((test) => (test.kind === "on" ? { ...test, reading } : test));
    });
    return () => { release(); listening.stop(); };
  }, []);
  // Starting a recording ends the test (the app closes it); a new
  // microphone moves the test to it.
  useEffect(() => { if (live) stop(); }, [recording]);
  useEffect(() => { if (live) start(); }, [mic]);
  const blocked = recording && mobile;

  const reading = test.kind === "on" ? test.reading : undefined;
  return (
    <div className="field mic-test-field">
      <div>
        <strong>Test microphone</strong>
        <small>
          {test.kind === "on" ? <>Listening to <b>{test.device}</b>. Speak, then play it back.</>
            : test.kind === "opening" ? "Opening the microphone…"
            : blocked ? "Stop the recording to test the microphone."
            : "Check that Monday hears the right microphone."}
        </small>
        {live && (
          <div className="mic-meter" role="meter" aria-label="Microphone level"
            aria-valuemin={0} aria-valuemax={1} aria-valuenow={reading?.level ?? 0}>
            <div className="mic-meter-fill" data-clipped={reading?.clipped || undefined}
              style={{ width: `${Math.round((reading?.level ?? 0) * 100)}%` }} />
          </div>
        )}
        {reading?.sampleRateHz != null && (
          <small className="mic-test-format">
            {(reading.sampleRateHz / 1000).toLocaleString()} kHz · {reading.channels === 1 ? "mono" : `${reading.channels} channels`}
            {" · "}{Math.floor(reading.heard)} s received
            {reading.clipped && " · too loud, clipping"}
          </small>
        )}
        {test.kind === "on" && reading === undefined && <small className="mic-test-format">Waiting for audio…</small>}
        {reading?.problem && <p className="setting-problem">No audio: {reading.problem}</p>}
        {test.kind === "failed" && <p className="setting-problem">{test.problem}</p>}
      </div>
      <div className="field-ctl">
        {live ? (
          <>
            {/* Played back during a recording, the clip would be recorded as system audio. */}
            <button type="button" className="btn" onClick={play} disabled={!canPlay || recording}
              title={recording ? "Not while recording" : undefined}>
              <Play size={14} aria-hidden="true" /> Play back
            </button>
            <button type="button" className="btn" onClick={stop}>
              <Square size={14} aria-hidden="true" /> Stop
            </button>
          </>
        ) : (
          <button type="button" className="btn" onClick={start} disabled={blocked}>
            <Mic size={14} aria-hidden="true" /> Test
          </button>
        )}
      </div>
    </div>
  );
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

      <MicTest mic={settings.mic} recording={recording} mobile={settings.mobile} />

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
          <small>{recording ? "Device changes apply right away, even to this recording." : "Reload if you plugged in a headset or mic."}</small>
        </div>
        <button type="button" className="btn" onClick={refresh}>
          <RefreshCw size={14} aria-hidden="true" /> Refresh devices
        </button>
      </div>

      {settings.gpuSupported && (
        <div className="field">
          <div>
            <strong>Speech processing</strong>
            <small>The graphics card frees up the processor but is rarely faster. Only the 0.6B Parakeet models and Orukeet can use it. Other speech models use the processor either way. Applies to the next recording.</small>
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

/** A model the person can download or delete. Both speech and cleanup models fit this shape. */
type ModelFile = { id: Pack; name: string; size: number; installed: boolean; credit: string };

function ModelsPage({ settings, models, change, run }: {
  settings: Overview["settings"];
  models: Overview["models"];
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const [deleting, setDeleting] = useState<ModelFile>();
  const { cleanup, cleanupModel } = settings.dictation;
  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Models</h3>
          <div className="sub">Monday runs these models on this device. Download the ones you need here.</div>
        </div>
      </div>

      <div className="settings-group">Speech</div>
      <div className="choices">
        {models.speech.map((model) => {
          const inUse = model.id === models.inUse;
          return (
            <ModelRow key={model.id} model={model} on={inUse} tag={model.languages} about={model.about}
              models={models} run={run} group="speech-model" pick={() => change({ kind: "speechModel", speech: model.id })}>
              {inUse
                ? <span className="model-using">In use</span>
                : <button type="button" className="btn ghost model-delete" onClick={() => setDeleting(model)}>Delete</button>}
            </ModelRow>
          );
        })}
      </div>
      <p className="models-note">
        If a model mishears someone's accent or language, try another one.
        Speaker detection and voice detection stay the same whichever model you pick.
        A new model applies from the next recording, import or dictation.
      </p>
      {models.speech.some(({ id }) => id.startsWith("whisper") || id.startsWith("moonshine")) && (
        <p className="models-note">
          Whisper and Moonshine do not say when each word was spoken. In a meeting, a line where two people talk goes to one of them.
        </p>
      )}

      {!settings.mobile && (
        <>
          <div className="settings-group">Dictation cleanup</div>
          <div className="choices">
            {models.cleanup.map((model) => {
              const chosen = model.id === cleanupModel;
              const inUse = chosen && cleanup;
              return (
                <ModelRow key={model.id} model={model} on={chosen && model.installed} tag={model.languages} about={model.about}
                  models={models} run={run} group="cleanup-model" pick={() => change({ kind: "cleanupModel", model: model.id })}>
                  {chosen && <span className="model-using">{inUse ? "In use" : "Cleanup is off"}</span>}
                  {!inUse && <button type="button" className="btn ghost model-delete" onClick={() => setDeleting(model)}>Delete</button>}
                </ModelRow>
              );
            })}
          </div>
          <p className="models-note">Turn cleanup on and pick its style in Dictation.</p>
        </>
      )}

      <Confirm open={deleting !== undefined} setOpen={(isOpen) => { if (!isOpen) setDeleting(undefined); }}
        title={`Delete ${deleting?.name ?? "this model"}?`} action="Delete model"
        confirm={() => { if (deleting) run(api.deleteModels(deleting.id)); }}>
        This frees {fileSize(deleting?.size ?? 0)}. You can download it again later.
      </Confirm>
    </>
  );
}

/** One model. Once it is on this device, clicking anywhere on it picks it.
 *  Its size is always at the top right; at the bottom right is its download,
 *  or `children` once it is on this device. */
function ModelRow({ model, on, tag, about, models, run, group, pick, children }: {
  model: ModelFile;
  on: boolean;
  tag?: string;
  about: string;
  models: Overview["models"];
  run: Run;
  /** The radio group: one model in it is picked at a time. */
  group: string;
  pick: () => void;
  children: ReactNode;
}) {
  const running = models.download;
  const mine = running?.pack === model.id ? running : null;
  const failed = models.failed?.pack === model.id ? models.failed.error : null;
  return (
    <div className={on ? "choice model on" : "choice model"}>
      <label className="model-pick" title={model.installed ? undefined : "Download it first"}>
        <input type="radio" name={group} aria-label={model.name} checked={on} disabled={!model.installed} onChange={pick} />
        <span className="radio" aria-hidden="true" />
      </label>
      <div className="model-top">
        <div className="model-title">
          <strong>{model.name}</strong>
          {model.installed && <span className="badge">On this device</span>}
          {tag !== undefined && <span className="badge lang">{tag}</span>}
        </div>
        <span className="model-size">{fileSize(model.size)}</span>
      </div>
      <small>{about}</small>
      {failed !== null && <p className="setting-problem">The download failed: {failed}</p>}
      <div className="model-foot">
        <small className="model-credit">{model.credit}</small>
        <div className="model-acts">
          {mine ? (
            <>
              <progress value={mine.done} max={mine.total} aria-label={`Downloading ${model.name}`} />
              <span className="model-progress">
                {fileSize(mine.done)} of {fileSize(mine.total)} · {percent(mine.done / Math.max(1, mine.total))}
              </span>
              <button type="button" className="btn ghost" onClick={() => run(api.cancelModelDownload())}>Cancel</button>
            </>
          ) : model.installed ? (
            children
          ) : (
            <button type="button" className="btn" disabled={running !== null}
              onClick={() => run(api.downloadModels(model.id))}
              title={running !== null ? "Another model is downloading" : undefined}>
              <Download size={14} aria-hidden="true" /> Download
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

const pasteChoices: readonly { value: PasteWith; label: string }[] = [
  { value: "ctrlV", label: "Ctrl+V" },
  { value: "ctrlShiftV", label: "Ctrl+Shift+V" },
  { value: "shiftInsert", label: "Shift+Insert" },
  { value: "copyOnly", label: "Copy only" },
];

/** Minutes unused before the speech model unloads; `null` keeps it loaded. */
const unloadChoices: readonly { minutes: number | null; label: string }[] = [
  { minutes: null, label: "Always" },
  { minutes: 5, label: "Unload after 5 minutes" },
  { minutes: 30, label: "Unload after 30 minutes" },
];

function DictationPage({ settings, models, change, openModels }: {
  settings: Overview["settings"];
  models: Overview["models"];
  change: (change: SettingChange) => void;
  openModels: () => void;
}) {
  const { dictation, dictate } = settings;
  const copyOnly = dictation.pasteWith === "copyOnly" && dictation.pasteApps.every((entry) => entry.with === "copyOnly");
  const unload = unloadChoices.some((choice) => choice.minutes === dictation.unloadSpeechModel)
    ? dictation.unloadSpeechModel
    : null;
  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Dictation</h3>
          <div className="sub">Speak into any app. Speech becomes text on this device.</div>
        </div>
      </div>

      <p className="settings-note">
        {settings.shortcuts === "own"
          ? <>Hold <kbd>{keyLabel(dictate.keys)}</kbd> to talk and let go to paste. Or tap it to talk hands-free, and tap again to finish. <kbd>Esc</kbd> stops and pastes nothing. Change the key in Shortcuts.</>
          : settings.shortcuts === "portal"
            ? dictate.keys !== ""
              ? <>Hold <kbd>{keyLabel(dictate.keys)}</kbd> to talk and let go to paste. Or tap it to talk hands-free, and tap again to finish. {settings.cancel.keys !== "" ? <><kbd>{keyLabel(settings.cancel.keys)}</kbd> stops and pastes nothing.</> : "Click ✕ on the overlay to stop and paste nothing."} Change keys in Shortcuts.</>
              : settings.canConfigureShortcuts
                ? <>Set a Dictate shortcut in Shortcuts. Hold it to talk and let go to paste, or tap to talk hands-free.</>
                : <>Bind <code>app.monday.Monday:dictate</code> in your compositor configuration. Hold it to talk and let go to paste, or tap to talk hands-free.</>
            : <>Bind a key in your desktop to <code>monday dictate</code>. Press it to start, and again to paste. Bind another to <code>monday cancel</code> to stop and paste nothing.</>}
      </p>

      <div className="settings-group">Pasting</div>
      <div className="field">
        <div>
          <strong>Paste key</strong>
          <small>Ctrl+Shift+V suits most terminals. “Copy only” leaves the text on the clipboard for you.</small>
        </div>
        <select aria-label="Paste key" value={dictation.pasteWith}
          onChange={({ currentTarget }) => change({ kind: "pasteWith", with: currentTarget.value as PasteWith })}>
          {pasteChoices.map((choice) => <option key={choice.value} value={choice.value}>{choice.label}</option>)}
        </select>
      </div>
      <PasteAppsSection pasteWith={dictation.pasteWith} pasteApps={dictation.pasteApps}
        change={change} />
      <div className="field">
        <div>
          <strong>Add a space</strong>
          <small>After the text, so the next dictation does not run into it.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Add a space"
          aria-checked={dictation.pasteSpace}
          onClick={() => change({ kind: "pasteSpace", on: !dictation.pasteSpace })} />
      </div>
      <div className="field">
        <div>
          <strong>Press Enter after pasting</strong>
          <small>{copyOnly ? "Off with “Copy only”." : "Sends a message in chat apps. Monday then puts your clipboard back."}</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Press Enter after pasting"
          aria-checked={dictation.pasteEnter && !copyOnly} disabled={copyOnly}
          onClick={() => change({ kind: "pasteEnter", on: !dictation.pasteEnter })} />
      </div>

      <div className="settings-group">While you speak</div>
      <div className="field">
        <div>
          <strong>Show the overlay</strong>
          <small>A small box that says “Listening” and “Transcribing”. Problems show even when it is off.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Show the overlay"
          aria-checked={dictation.overlay}
          onClick={() => change({ kind: "dictationOverlay", on: !dictation.overlay })} />
      </div>
      <div className="field">
        <div>
          <strong>Where the overlay shows</strong>
          <small>Top suits chat apps and terminals, which type at the bottom.</small>
        </div>
        <div className="seg" role="group" aria-label="Where the overlay shows">
          <button type="button" aria-pressed={dictation.overlayAt === "bottom"}
            onClick={() => change({ kind: "overlayAt", at: "bottom" })}>Bottom</button>
          <button type="button" aria-pressed={dictation.overlayAt === "top"}
            onClick={() => change({ kind: "overlayAt", at: "top" })}>Top</button>
        </div>
      </div>
      <div className="field">
        <div>
          <strong>Start and stop sounds</strong>
          <small>Shared with recordings.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Start and stop sounds"
          aria-checked={settings.chimes}
          onClick={() => change({ kind: "chimes", on: !settings.chimes })} />
      </div>
      <div className="field">
        <div>
          <strong>Microphone</strong>
          <small>Dictation uses the Recording microphone: {settings.mic ?? "System default"}.</small>
        </div>
      </div>
      <div className="field">
        <div>
          <strong>Record dictation in meetings</strong>
          <small>
            Off by default: Monday leaves dictated speech out of its meeting mic track.
            Turn this on to include it and label it as dictation in the transcript.
            This does not mute you in your call app.
          </small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Record dictation in meetings"
          aria-checked={dictation.recordInMeeting}
          onClick={() => change({ kind: "recordDictationInMeeting", on: !dictation.recordInMeeting })} />
      </div>

      <CleanupSection dictation={dictation} models={models.cleanup} change={change} openModels={openModels} />

      <CommandSection settings={settings} change={change} />

      <div className="settings-group">Memory</div>
      <div className="field">
        <div>
          <strong>Keep the speech model loaded</strong>
          <small>It takes about 1.5 s to load. Unloading it also unloads cleanup, which otherwise unloads after 5 minutes.</small>
        </div>
        <select aria-label="Keep the speech model loaded" value={unload ?? ""}
          onChange={({ currentTarget }) => change({
            kind: "unloadSpeechModel",
            minutes: currentTarget.value === "" ? null : Number(currentTarget.value),
          })}>
          {unloadChoices.map((choice) => (
            <option key={choice.label} value={choice.minutes ?? ""}>{choice.label}</option>
          ))}
        </select>
      </div>
    </>
  );
}

/** Per-application paste-key overrides, with open-window suggestions. */
function PasteAppsSection({ pasteWith, pasteApps, change }: {
  pasteWith: PasteWith;
  pasteApps: PasteApp[];
  change: (change: SettingChange) => void;
}) {
  const [app, setApp] = useState("");
  const [withKey, setWithKey] = useState<PasteWith>(pasteWith === "ctrlV" ? "ctrlShiftV" : "ctrlV");
  const [openApps, setOpenApps] = useState<string[]>([]);
  const [loadingApps, setLoadingApps] = useState(true);
  const [appsFailed, setAppsFailed] = useState(false);

  const refreshOpenApps = () => {
    setLoadingApps(true);
    void api.openApps().then((apps) => {
      setOpenApps(apps);
      setAppsFailed(false);
    }, () => {
      setOpenApps([]);
      setAppsFailed(true);
    }).finally(() => setLoadingApps(false));
  };
  useEffect(refreshOpenApps, []);

  const appKey = (name: string) => name.trim().toLowerCase().replace(/\.(exe|desktop)$/, "");
  const configured = new Set(pasteApps.map((entry) => appKey(entry.app)));
  const suggestions = openApps.filter((name) => !configured.has(appKey(name)));

  return (
    <div className="field paste-apps-field">
      <div>
        <strong>Paste key per app</strong>
        <small>
          Use a different paste key for specific apps, such as Ctrl+Shift+V for a terminal.
          Choose an open app or type its name. Applies to dictation and Paste last.
        </small>
      </div>
      <div className="paste-apps">
        {pasteApps.length > 0 && (
          <ul className="paste-app-list" aria-label="Per-app paste overrides">
            {pasteApps.map((entry) => (
              <li key={entry.app}>
                <span className="paste-app-name">{entry.app}</span>
                <select aria-label={`Paste key for ${entry.app}`} value={entry.with}
                  onChange={({ currentTarget }) => change({
                    kind: "setPasteApp",
                    app: entry.app,
                    with: currentTarget.value as PasteWith,
                  })}>
                  {pasteChoices.map((choice) => (
                    <option key={choice.value} value={choice.value}>{choice.label}</option>
                  ))}
                </select>
                <button type="button" className="btn sm remove" aria-label={`Remove ${entry.app}`}
                  onClick={() => change({ kind: "removePasteApp", app: entry.app })}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
        <form className="paste-app-add" onSubmit={(event) => {
          event.preventDefault();
          const trimmed = app.trim();
          if (!trimmed) return;
          change({ kind: "setPasteApp", app: trimmed, with: withKey });
          setApp("");
        }}>
          <Combobox items={suggestions} value={app || null} query={app} allowCustomValue
            onQueryChange={setApp} onValueChange={(value) => setApp(value ?? "")}
            onOpenChange={(open) => { if (open) refreshOpenApps(); }}>
            <div className="paste-app-input">
              <ComboboxInput aria-label="Application name" placeholder="Choose or type an application" />
              <ComboboxTrigger aria-label="Show open applications">
                <ChevronDown size={14} aria-hidden="true" />
              </ComboboxTrigger>
            </div>
            <ComboboxContent className="paste-app-options">
              <ComboboxList aria-label="Open applications" />
              <ComboboxEmpty className="paste-app-empty">
                {loadingApps ? "Finding open applications…"
                  : appsFailed ? "Could not list open apps. You can still type an application name."
                  : "No matching open apps. You can still type an application name."}
              </ComboboxEmpty>
            </ComboboxContent>
          </Combobox>
          <select aria-label="Paste key for new application" value={withKey}
            onChange={({ currentTarget }) => setWithKey(currentTarget.value as PasteWith)}>
            {pasteChoices.map((choice) => (
              <option key={choice.value} value={choice.value}>{choice.label}</option>
            ))}
          </select>
          <button type="submit" className="btn" disabled={app.trim() === ""}>Add</button>
        </form>
      </div>
    </div>
  );
}

const stylingChoices: readonly { value: CleanupStyle["styling"]; label: string }[] = [
  { value: "casual", label: "Casual" },
  { value: "semi-casual", label: "Semi-casual" },
  { value: "semi-formal", label: "Semi-formal" },
  { value: "formal", label: "Formal" },
];

/** The cleanup model menu's last option, which opens the Models tab instead of choosing a model. */
const manageModels = "manage";

/** Tidying dictations: the switch, the model and the style. Downloads live in Models. */
function CleanupSection({ dictation, models, change, openModels }: {
  dictation: Overview["settings"]["dictation"];
  models: Overview["models"]["cleanup"];
  change: (change: SettingChange) => void;
  openModels: () => void;
}) {
  const installed = models.filter((model) => model.installed);
  const model = installed.find(({ id }) => id === dictation.cleanupModel);
  const on = dictation.cleanup && model !== undefined;
  const style = dictation.cleanupStyle;
  const restyle = (patch: Partial<CleanupStyle>) => change({ kind: "cleanupStyle", style: { ...style, ...patch } });

  return (
    <>
      <div className="settings-group">Cleanup</div>
      <div className="field">
        <div>
          <strong>Clean up dictations</strong>
          <small>
            {model
              ? <>Removes filler words like “um”, fixes punctuation and can make lists. It runs on this device with {model.name}. Larger models take longer.</>
              : installed.length > 0
                ? <>Choose a model below to turn this on.</>
                : <>Download a cleanup model in Models to turn this on.</>}
          </small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Clean up dictations"
          aria-checked={on} disabled={!model}
          onClick={() => change({ kind: "cleanup", on: !dictation.cleanup })} />
      </div>
      <div className="field">
        <div>
          <strong>Model</strong>
          <small>Cleanup models on this device. Download or delete them in Models.</small>
        </div>
        <select aria-label="Cleanup model" value={model?.id ?? ""}
          onChange={({ currentTarget: { value } }) => {
            if (value === manageModels) openModels();
            else change({ kind: "cleanupModel", model: value as CleanupModel });
          }}>
          {!model && <option value="" disabled>{installed.length > 0 ? "Choose a model" : "None downloaded"}</option>}
          {installed.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
          <option value={manageModels}>{installed.length > 0 ? "Manage models…" : "Download a model…"}</option>
        </select>
      </div>

      <div className="field">
        <div>
          <strong>Style</strong>
          <small>Casual keeps your phrasing in lowercase. Formal writes out “I am” and “cannot”.</small>
        </div>
        <select aria-label="Cleanup style" value={style.styling}
          onChange={({ currentTarget }) => restyle({ styling: currentTarget.value as CleanupStyle["styling"] })}>
          {stylingChoices.map((choice) => <option key={choice.value} value={choice.value}>{choice.label}</option>)}
        </select>
      </div>
      <div className="field">
        <div>
          <strong>Make lists</strong>
          <small>Three or more items you list become bullet points.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Make lists"
          aria-checked={style.structure === "lists"}
          onClick={() => restyle({ structure: style.structure === "lists" ? "prose" : "lists" })} />
      </div>
      <div className="field">
        <div>
          <strong>Write as an email</strong>
          <small>Puts a greeting and a sign-off on lines of their own.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Write as an email"
          aria-checked={style.context === "email"}
          onClick={() => restyle({ context: style.context === "email" ? "general" : "email" })} />
      </div>

    </>
  );
}

const commandChoices: { value: NotesChoice; label: string }[] = [
  { value: "off", label: "Off" },
  { value: "ollama", label: "Ollama" },
  { value: "claude", label: "Claude" },
  { value: "codex", label: "Codex" },
];

/** Command mode (#82): which provider rewrites the selected text. */
function CommandSection({ settings, change }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
}) {
  const { dictation, command, notes } = settings;
  const choice = dictation.commandProvider;
  const keys = settings.shortcuts !== "external" && command.keys !== ""
    ? <>hold <kbd>{keyLabel(command.keys)}</kbd></>
    : settings.shortcuts === "external"
      ? <>press the key you bound to <code>monday command</code></>
      : <>hold your Command shortcut (set it in Shortcuts)</>;
  const detail = choice === "off"
    ? "Command mode does nothing until you choose who rewrites."
    : choice === "ollama"
      ? notes.ollamaModel === null
        ? "Choose an Ollama model in Meeting notes first. Command mode uses the same one."
        : `Uses ${notes.ollamaModel}, the Ollama model chosen in Meeting notes.`
      : choice === "claude"
        ? "Uses your own claude command and Claude subscription."
        : "Uses your own codex command and ChatGPT subscription.";

  return (
    <>
      <div className="settings-group">Command mode</div>
      <p className="settings-note">
        Select text in any app, then {keys} and say how to change it, such as “make it shorter” or “translate to French”.
        Monday pastes the rewrite over your selection. If another window comes in front meanwhile, the rewrite is only copied.
      </p>
      <div className="field">
        <div>
          <strong>Rewrite with</strong>
          <small>{detail}</small>
          {choice !== "off" && (
            <small className="dest">
              {dictation.commandRecipient !== null
                ? <><Cloud size={13} aria-hidden="true" /> Your selected text and instruction are sent to {dictation.commandRecipient}</>
                : <><Lock size={13} aria-hidden="true" /> Your selected text stays on this device</>}
            </small>
          )}
        </div>
        <select aria-label="Rewrite with" value={choice}
          onChange={({ currentTarget }) => change({ kind: "commandProvider", choice: currentTarget.value as NotesChoice })}>
          {commandChoices.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
        </select>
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
          <div className="rpreview-who">Priya <span>0:05:26</span></div>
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
  const capturing: ShortcutName | null = settings.record.capturing ? "record"
    : settings.pause.capturing ? "pause"
    : settings.mark.capturing ? "mark"
    : settings.dictate.capturing ? "dictate"
    : settings.pasteLast.capturing ? "pasteLast"
    : settings.command.capturing ? "command"
    : null;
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

  const mode = settings.shortcuts;
  const configure = () => run(api.configureShortcuts());

  return (
    <>
      <div className="dbody-head">
        <div style={{ flex: 1 }}>
          <h3>Shortcuts</h3>
          <div className="sub">
            {mode === "portal"
              ? "Managed by your desktop. These work even while Monday is in the background."
              : "These work even while Monday is in the background."}
          </div>
        </div>
        {mode === "portal" && settings.canConfigureShortcuts && (
          <button type="button" className="btn" onClick={configure}>Configure shortcuts…</button>
        )}
      </div>

      {mode === "portal" && settings.shortcutsError !== null && (
        <p className="setting-problem" role="alert" style={{ marginBottom: 12 }}>{settings.shortcutsError}</p>
      )}

      {mode === "portal" && !settings.canConfigureShortcuts && (
        <p className="settings-note">
          Your desktop manages these shortcuts through its own configuration instead of a shortcut dialog. Bind the shortcut IDs below in your compositor (for example in Hyprland: <code>bind = CTRL ALT, R, global, app.monday.Monday:record</code>).
        </p>
      )}

      <div className="field">
        <div>
          <strong>Recording shortcut</strong>
          <small>Starts and stops recording from any app.</small>
        </div>
        <ShortcutControl which="record" name="recording" setting={settings.record} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="record"
          command="toggle" problem={capturing === "record" ? problem : undefined} run={run} change={change} />
      </div>

      <div className="field">
        <div>
          <strong>Pause shortcut</strong>
          <small>Pauses and resumes a recording. Nothing is recorded while paused.</small>
        </div>
        <ShortcutControl which="pause" name="pause" setting={settings.pause} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="pause"
          command="pause" problem={capturing === "pause" ? problem : undefined} run={run} change={change} />
      </div>

      <div className="field">
        <div>
          <strong>Mark moment</strong>
          <small>Saves the current recording timestamp without switching windows.</small>
        </div>
        <ShortcutControl which="mark" name="mark moment" setting={settings.mark} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="mark"
          command="mark" problem={capturing === "mark" ? problem : undefined} run={run} change={change} />
      </div>

      <div className="settings-group">Dictation</div>
      <div className="field">
        <div>
          <strong>Dictate</strong>
          <small>{mode !== "external"
            ? "Hold to talk and let go to paste. Tap to talk hands-free, and tap again to finish."
            : "Press to start, and again to paste."}</small>
        </div>
        <ShortcutControl which="dictate" name="dictation" setting={settings.dictate} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="dictate"
          command="dictate" problem={capturing === "dictate" ? problem : undefined} run={run} change={change} />
      </div>
      <div className="field">
        <div>
          <strong>Paste last dictation</strong>
          <small>Pastes it again where you are typing now.</small>
        </div>
        <ShortcutControl which="pasteLast" name="paste last" setting={settings.pasteLast} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="paste-last"
          command="paste-last" problem={capturing === "pasteLast" ? problem : undefined} run={run} change={change} />
      </div>
      <div className="field">
        <div>
          <strong>Command</strong>
          <small>{mode !== "external"
            ? "Select text, then hold this and say how to rewrite it. Tap to talk hands-free."
            : "Select text, press this, say how to rewrite it, and press it again."}</small>
        </div>
        <ShortcutControl which="command" name="command" setting={settings.command} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="command"
          command="command" problem={capturing === "command" ? problem : undefined} run={run} change={change} />
      </div>
      {mode === "portal" && (
        <div className="field">
          <div>
            <strong>Cancel dictation</strong>
            <small>Stops and pastes nothing. You can also click ✕ on the overlay.</small>
          </div>
          <PortalShortcutControl name="cancel dictation" setting={settings.cancel} portalId="cancel"
            canConfigure={settings.canConfigureShortcuts} configure={configure} />
        </div>
      )}
      {mode === "external" && (
        <div className="field">
          <div>
            <strong>Cancel dictation</strong>
            <small>Stops and pastes nothing. Wayland does not let Monday see Esc, so bind this or click ✕ on the overlay.</small>
          </div>
          <small style={{ maxWidth: 280 }}>Bind a key to <code>monday cancel</code>.</small>
        </div>
      )}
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
          Audio recordings, transcripts, dictation and speech models stay on this device. Dictation keeps no audio. Your last 10 dictations are kept as text in memory, and cleared when Monday quits. Nothing leaves the machine unless you explicitly send a transcript to a cloud notes provider, or choose a cloud provider for command mode.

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
function ShortcutControl({ which, name, setting, mode, canConfigure, configure, portalId, command, problem, run, change }: {
  which: ShortcutName;
  /** Names the shortcut in its buttons' labels. */
  name: string;
  setting: ShortcutSetting;
  mode: ShortcutsMode;
  canConfigure: boolean;
  configure: () => void;
  portalId: string;
  command: string;
  /** Why the keys pressed while capturing were refused. */
  problem: string | undefined;
  run: Run;
  change: (change: SettingChange) => void;
}) {
  const { capturing } = setting;

  if (mode === "external") {
    return (
      <small style={{ maxWidth: 280 }}>
        Wayland gives shortcuts to your desktop. Bind a key there to <code>monday {command}</code>, such as {setting.defaultKeys}.
      </small>
    );
  }

  if (mode === "portal") {
    return <PortalShortcutControl name={name} setting={setting} portalId={portalId} canConfigure={canConfigure} configure={configure} />;
  }

  return (
    <div>
      <div className="field-ctl">
        {capturing ? <span className="setting-value">Press new shortcut… (Esc to cancel)</span> : <kbd>{keyLabel(setting.keys)}</kbd>}
        <button type="button" className="btn" aria-label={`${capturing ? "Cancel" : "Change"} ${name} shortcut`}
          onClick={() => run(api.captureShortcut(capturing ? null : which))}>
          {capturing ? "Cancel" : "Change"}
        </button>
        {!capturing && setting.keys !== setting.defaultKeys && (
          <button type="button" className="btn ghost" onClick={() => change({ kind: "defaultShortcut", which })}>
            Use {keyLabel(setting.defaultKeys)}
          </button>
        )}
      </div>
      {(capturing ? problem : setting.error) && (
        <p className="setting-problem">{capturing ? problem : setting.error}</p>
      )}
    </div>
  );
}

/** One portal-managed shortcut: shows the desktop's active trigger and opens the desktop shortcut dialog. */
function PortalShortcutControl({ name, setting, portalId, canConfigure, configure }: {
  name: string;
  setting: ShortcutSetting;
  portalId: string;
  canConfigure: boolean;
  configure: () => void;
}) {
  return (
    <div>
      <div className="field-ctl">
        {setting.keys !== ""
          ? <kbd>{keyLabel(setting.keys)}</kbd>
          : canConfigure
            ? <span className="setting-value">Not set</span>
            : <code>app.monday.Monday:{portalId}</code>}
        {canConfigure && (
          <button type="button" className="btn" aria-label={`Change ${name} shortcut`} onClick={configure}>
            Change
          </button>
        )}
      </div>
      {setting.error && <p className="setting-problem">{setting.error}</p>}
    </div>
  );
}
