import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { AudioLines, BookA, BookOpen, Boxes, Calendar, ChevronDown, ChevronLeft, ChevronRight, Cloud, Download, FileText, Gauge, HardDrive, Keyboard, Lock, Mic, Plug, RefreshCw, Search, Sparkles, Sun, Trash2, Type, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import { AppPicker } from "./AppPicker";
import { AppearancePage } from "./Appearance";
import { CalendarPage } from "./CalendarSettings";
import { ObsidianPage } from "./ObsidianSettings";
import type { Devices, LanguageModel, NotesSettings as NotesPreferences, Overview, Pack, PasteApp, PasteWith, SettingChange, Update } from "./bindings";
import { LanguagePicker } from "./LanguagePicker";
import { canAutoWriteNotes } from "./notes";
import { readingOption, readingOptions, type ReadingKey, type ReadingPrefs } from "./reading";
import { Confirm } from "./Confirm";
import { DictationStrip } from "./Dictation";
import { RecordingStrip } from "./Recording";
import { NotReady, checkHarnesses, keepsCopyNotice, languageName, readinessText, useHarnesses } from "./providers";
import { DeviceSelect, MicTest, PortalShortcutControl, ShortcutControl, useShortcutCapture } from "./SetupControls";
import { useShell, useSwipe } from "./shell";
import { TemplateEditor, TemplateList, TemplateSelect, type EditedTemplate } from "./Templates";
import { fileSize, isMac, keyLabel, percent, sentTo } from "./text";
import type { AppearancePrefs } from "./theme";
import { SettingsTransferSection } from "./SettingsTransfer";
import { WordsPage } from "./Words";

type Run = (request: Promise<unknown>) => void;
export type SettingsTab = "recording" | "calendar" | "obsidian" | "models" | "providers" | "dictation" | "words" | "notes" | "templates" | "appearance" | "reading" | "shortcuts" | "storage" | "performance" | "updates";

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
        options: ["Theme", "Light", "Dark", "Match system", "Colour scheme", "Accent colour", "CSS snippets", "Colour speaker names", "Setup guide", "Welcome"] },
      { id: "reading", label: "Reading", icon: <Type size={16} aria-hidden="true" />,
        options: ["Font", "OpenDyslexic", "Atkinson", "Text size", "Line spacing", "Line width"] },
    ],
  },
  {
    title: "Capture & notes",
    items: [
      { id: "recording", label: "Recording", icon: <Mic size={16} aria-hidden="true" />,
        options: ["Microphone", "Test microphone", "System audio output", "Start and stop sounds", "Recording reminder"] },
      { id: "dictation", label: "Dictation", icon: <AudioLines size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Modes", "Cleanup", "Style", "Keep the mode I pick", "Paste key", "Paste key per app", "Add a space", "Press Enter after pasting", "Show the overlay", "Record dictation in meetings", "Keep the speech model loaded"] },
      { id: "notes", label: "Meeting notes", icon: <Sparkles size={16} aria-hidden="true" />,
        options: ["Write notes automatically", "Default template"] },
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
        options: ["Speech model", "Parakeet", "Cohere Transcribe", "Whisper", "Moonshine", "Language", "Dictation cleanup models", "Language models", "Download"] },
      { id: "providers", label: "Providers", icon: <Plug size={16} aria-hidden="true" />,
        options: ["Language model providers", "Ollama", "Ollama server URL", "Claude", "Codex", "Gemini", "Antigravity"] },
      { id: "words", label: "Words", icon: <BookA size={16} aria-hidden="true" />,
        options: ["Names and spelling", "Replace words", "Snippets"] },
      { id: "templates", label: "Templates", icon: <FileText size={16} aria-hidden="true" />,
        options: ["Notes prompts", "New template"] },
      { id: "shortcuts", label: "Shortcuts", icon: <Keyboard size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Recording shortcut", "Pause shortcut", "Dictate", "Change mode", "Paste last dictation", "Command", "Cancel dictation"] },
      { id: "storage", label: "Storage", icon: <HardDrive size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Save meetings as Markdown", "Export folder", "Where meetings are kept", "Import settings", "Export settings", "Backup", "Word list", "Modes"] },
      { id: "performance", label: "Performance", icon: <Gauge size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Release window memory when closed", "Memory", "Tray", "Background"] },
      { id: "updates", label: "Updates", icon: <RefreshCw size={16} aria-hidden="true" />, desktopOnly: true,
        options: ["Check for updates", "Check now", "Version"] },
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
export function SettingsDialog({ open, setOpen, tab, setTab, overview, appearance, updateAppearance, reading, updateReading, openWelcome, openMeeting, openModes, onDirtyChange, run }: {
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
  openWelcome: () => void;
  /** Shows New meeting, where meetings' models are picked. */
  openMeeting: () => void;
  /** Shows the Dictation page, where the modes are. */
  openModes: () => void;
  /** Reports whether an unsaved template edit is open in Settings. */
  onDirtyChange?: (dirty: boolean) => void;
  run: Run;
}) {
  const [editing, setEditing] = useState<EditedTemplate>();
  const [edited, setEdited] = useState<EditedTemplate>();
  const [dirty, setDirty] = useState(false);
  const [pendingNav, setPendingNav] = useState<Leave>();

  function updateDirty(next: boolean) {
    setDirty(next);
    onDirtyChange?.(next);
  }

  function edit(template: EditedTemplate) {
    setEditing(template);
    setEdited(template);
    updateDirty(false);
  }

  function applyLeave(target: Leave) {
    setEditing(undefined);
    updateDirty(false);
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
                  <TemplateEditor template={editing} setDirty={updateDirty}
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
                    openWelcome={openWelcome}
                    openMeeting={() => {
                      applyLeave({ kind: "dialog" });
                      openMeeting();
                    }}
                    openModes={() => {
                      applyLeave({ kind: "dialog" });
                      openModes();
                    }}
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

function SettingsPage({ tab, overview, appearance, updateAppearance, reading, updateReading, openWelcome, openMeeting, openModes, run, edit, edited, openTab }: {
  tab: SettingsTab;
  overview: Overview;
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
  openWelcome: () => void;
  openMeeting: () => void;
  openModes: () => void;
  run: Run;
  edit: (template: EditedTemplate) => void;
  edited: EditedTemplate | undefined;
  openTab: (tab: SettingsTab) => void;
}) {
  const { layout } = useShell();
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
    return <ModelsPage settings={settings} models={overview.models} run={run} openTab={openTab} openMeeting={openMeeting} openModes={openModes} />;
  }
  if (tab === "providers") {
    return <ProvidersPage settings={settings.notes} mobile={settings.mobile} change={change} run={run} />;
  }
  if (tab === "dictation") {
    return <DictationPage settings={settings} change={change} run={run} openModes={openModes} />;
  }
  if (tab === "words") {
    return <WordsPage desktop={!settings.mobile} />;
  }
  if (tab === "notes") {
    return <NotesPage settings={settings.notes} change={change} />;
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
        openWelcome={openWelcome}
        desktop={!overview.settings.mobile}
        strip={layout === "phone" && overview.recording && (
          <RecordingStrip overview={overview} recording={overview.recording} run={run} />
        )}
        run={run}
      />
    );
  }
  if (tab === "reading") {
    return <ReadingPage reading={reading} updateReading={updateReading} />;
  }
  if (tab === "shortcuts") {
    return <ShortcutsPage settings={settings} change={change} run={run} />;
  }
  if (tab === "performance") {
    return <PerformancePage releaseWindowMemory={settings.releaseWindowMemory} change={change} />;
  }
  if (tab === "updates") {
    return <UpdatesPage update={overview.update} checkUpdates={settings.checkUpdates} change={change} run={run} />;
  }
  return (
    <StoragePage
      settings={settings}
      appearance={appearance}
      updateAppearance={updateAppearance}
      reading={reading}
      updateReading={updateReading}
      change={change}
      run={run}
    />
  );
}

/** Device pickers and capture preferences. */

function RecordingPage({ settings, recording, change, run }: {
  settings: Overview["settings"];
  recording: boolean;
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const [devices, setDevices] = useState<Devices>();
  const refresh = () => run(api.devices().then(setDevices));

  useEffect(() => { refresh(); }, []);

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Recording</h3>
          <div className="sub">Audio devices for meetings.</div>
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

      <div className="field">
        <div>
          <strong>Start and stop sounds</strong>
          <small>Plays a chime when recording starts and stops.</small>
        </div>
        <button type="button" className="toggle" role="switch"
          aria-label="Start and stop sounds"
          aria-checked={settings.chimes}
          onClick={() => change({ kind: "chimes", on: !settings.chimes })} />
      </div>

      <div className="field">
        <div>
          <strong>Recording reminder</strong>
          <small>Reminds you to let people know when recording starts.</small>
        </div>
        <button type="button" className="toggle" role="switch"
          aria-label="Recording reminder"
          aria-checked={settings.consentReminder}
          onClick={() => change({ kind: "consentReminder", on: !settings.consentReminder })} />
      </div>
    </>
  );
}

/** A model Monday can download, run and delete, voice or language, with what uses it. */
type ModelFile = {
  id: Pack;
  name: string;
  languages: string;
  brief: string;
  tags: readonly string[];
  recommended: boolean;
  about: string;
  credit: string;
  size: number;
  installed: boolean;
  /** Where it is used, such as "Meetings" or "Dictation · Email". It cannot be deleted while used. */
  uses: readonly string[];
  /** Meetings use it, so New meeting is where to pick another. */
  meetings: boolean;
};

type ModelList = "Installed" | "Voice" | "Language";

/**
 * Downloads, storage and deleting (#31). Models are picked where they are
 * used, so this page only links there. Each row opens to say what the model is
 * for and what uses it; its licence opens from there.
 */
function ModelsPage({ settings, models, run, openTab, openMeeting, openModes }: {
  settings: Overview["settings"];
  models: Overview["models"];
  run: Run;
  openTab: (tab: SettingsTab) => void;
  openMeeting: () => void;
  openModes: () => void;
}) {
  const [list, setList] = useState<ModelList>("Installed");
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<Pack>();
  const [deleting, setDeleting] = useState<ModelFile>();
  const [notice, setNotice] = useState<string>();
  const [dismissed, setDismissed] = useState<Overview["models"]["failed"]>(null);
  // The running download's Cancel, which may be scrolled away.
  const [cancel, setCancel] = useState<HTMLButtonElement | null>(null);
  const cancelHidden = useOutOfView(cancel);
  const dictation = !settings.mobile;

  const voice: ModelFile[] = models.speech.map((model) => ({
    ...model,
    meetings: model.id === models.inUse,
    uses: [...(model.id === models.inUse ? ["Meetings"] : []), ...model.usedBy.map((mode) => `Dictation · ${mode}`)],
  }));
  const language: ModelFile[] = dictation ? models.cleanup.map((model) => ({
    ...model,
    meetings: false,
    uses: [...model.usedBy.map((mode) => `Dictation · ${mode}`), ...(model.commandMode ? ["Command mode"] : [])],
  })) : [];
  const all = [...voice, ...language];
  const installed = all.filter((model) => model.installed);
  const unused = installed.filter((model) => model.uses.length === 0);
  const total = (files: readonly ModelFile[]) => fileSize(files.reduce((sum, { size }) => sum + size, 0));
  const lists: Record<ModelList, readonly ModelFile[]> = { Installed: installed, Voice: voice, Language: language };
  const job = models.download;
  const failed = models.failed !== dismissed ? models.failed : null;
  const nameOf = (id: Pack) => all.find((model) => model.id === id)?.name ?? id;
  const typed = query.trim().toLowerCase();
  const matches = (model: ModelFile) => typed === "" || [model.name, model.languages, ...model.tags].join(" ").toLowerCase().includes(typed);
  const shown = lists[list].filter(matches);

  useEffect(() => {
    if (notice === undefined) return;
    const timer = window.setTimeout(() => setNotice(undefined), 5000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  const meetingLink = <button type="button" className="link-btn" onClick={openMeeting}>New meeting</button>;
  const modesLink = <button type="button" className="link-btn" onClick={openModes}>Dictation modes</button>;
  const providersLink = <button type="button" className="link-btn" onClick={() => openTab("providers")}>Providers</button>;

  function show(to: ModelList) {
    setList(to);
    setQuery("");
    setOpen(undefined);
    setNotice(undefined);
  }

  function row(model: ModelFile) {
    const mine = job?.pack === model.id ? job : null;
    const problem = failed?.pack === model.id ? failed.error : null;
    const expanded = open === model.id;
    const used = model.uses.length > 0;
    const dictationUse = model.uses.some((use) => use !== "Meetings");
    return (
      <div className={expanded ? "model-row open" : "model-row"} key={model.id}>
        <button type="button" className="model-name" aria-expanded={expanded} aria-controls={expanded ? `model-${model.id}` : undefined}
          onClick={() => setOpen(expanded ? undefined : model.id)}>
          <ChevronRight size={16} aria-hidden="true" />
          <span className="model-label">{model.name}</span>
          <span className="model-tags">
            {model.recommended && <span className="recommended">Recommended</span>}
            {model.tags.map((tag) => <span key={tag}>{tag}</span>)}
            <small>{model.languages}</small>
          </span>
        </button>
        <span className="model-size">{fileSize(model.size)}</span>
        <div className="model-action">
          {mine ? (
            <button ref={setCancel} type="button" className="btn" onClick={() => run(api.cancelModelDownload())}>Cancel</button>
          ) : model.installed ? (
            used
              ? <span className="model-in-use"><Lock size={14} aria-hidden="true" /> In use</span>
              : <button type="button" className="btn" aria-label={`Delete ${model.name}`} onClick={() => setDeleting(model)}>
                <Trash2 size={15} aria-hidden="true" /> Delete
              </button>
          ) : (
            <button type="button" className="btn" disabled={job !== null} aria-label={`${problem ? "Retry" : "Download"} ${model.name}`}
              title={job !== null ? "Another model is downloading" : undefined} onClick={() => run(api.downloadModels(model.id))}>
              <Download size={15} aria-hidden="true" /> {problem ? "Retry" : "Download"}
            </button>
          )}
        </div>
        {mine && (
          <div className="model-progress">
            <progress value={mine.done} max={mine.total} aria-label={`Downloading ${model.name}`} />
            <span>{fileSize(mine.done)} of {fileSize(mine.total)} · {percent(mine.done / Math.max(1, mine.total))}</span>
          </div>
        )}
        {problem && <p className="model-problem" role="alert">The download failed: {problem}</p>}
        {expanded && (
          <div className="model-details" id={`model-${model.id}`}>
            <p>{model.brief}</p>
            {used && (
              <div className="model-uses">
                <strong>Used by</strong>
                <ul aria-label={`Uses of ${model.name}`}>{model.uses.map((use) => <li key={use}>{use}</li>)}</ul>
                <p className="model-switch">
                  Before deleting, switch models in {model.meetings && meetingLink}
                  {model.meetings && dictationUse && " and "}{dictationUse && modesLink}.
                </p>
              </div>
            )}
            <details>
              <summary><ChevronRight size={14} aria-hidden="true" /> Model details and licence</summary>
              <p>{model.about}</p>
              {/^(whisper|moonshine)/.test(model.id) && <p>No word timing. Overlapping speech may go to one speaker.</p>}
              <p>{model.credit}</p>
            </details>
          </div>
        )}
      </div>
    );
  }

  function group(title: string, files: readonly ModelFile[]) {
    const found = files.filter(matches);
    if (found.length === 0) return null;
    return (
      <section className="model-group" key={title} aria-label={title}>
        <h4>{title} <span>{found.length}</span></h4>
        <div className="model-list">{found.map(row)}</div>
      </section>
    );
  }

  const jobShown = job !== null && shown.some(({ id }) => id === job.pack);
  const failedShown = failed !== null && shown.some(({ id }) => id === failed.pack);

  return (
    <div className="models-page">
      <div className="models-head">
        <h3>Models</h3>
        <span>
          <HardDrive size={16} aria-hidden="true" />
          {installed.length} installed · {total(installed)}{unused.length > 0 && <> · {total(unused)} not in use</>}
        </span>
      </div>
      <p className="sub">
        Choose models in {meetingLink}{dictation && <> or {modesLink}</>}. Connect services in {providersLink}.
      </p>

      <div className="models-tabs" role="group" aria-label="Model lists">
        {(dictation ? ["Installed", "Voice", "Language"] as const : ["Installed", "Voice"] as const).map((name) => (
          <button key={name} type="button" aria-pressed={list === name} onClick={() => show(name)}>
            {name} <span>{lists[name].length}</span>
          </button>
        ))}
      </div>

      {job !== null && (!jobShown || cancelHidden) && (
        <div className="models-status sticky" role="status">
          Downloading {nameOf(job.pack)} · {percent(job.done / Math.max(1, job.total))}
          <button type="button" className="link-btn" onClick={() => run(api.cancelModelDownload())}>Cancel</button>
        </div>
      )}
      {failed !== null && !failedShown && (
        <div className="models-status failure" role="alert">
          <span>{nameOf(failed.pack)} did not download.</span>
          <button type="button" className="link-btn" onClick={() => run(api.downloadModels(failed.pack))}>Retry</button>
          <button type="button" className="link-btn" onClick={() => setDismissed(failed)}>Dismiss</button>
        </div>
      )}
      {job === null && failed === null && notice !== undefined && <div className="models-status" role="status">{notice}</div>}

      {list === "Installed" ? (
        installed.length === 0
          ? <p className="sub">No models installed. Open Voice{dictation && " or Language"} to download one.</p>
          : <>
            {group("Voice models", voice.filter((model) => model.installed))}
            {group("Language models", language.filter((model) => model.installed))}
          </>
      ) : (
        <>
          <div className="models-browse">
            <p>
              {list === "Voice"
                ? "Transcribe meetings and dictation."
                : <>Tidy dictation on this device. For meeting notes, use {providersLink}.</>}
            </p>
            <div className="models-search">
              <Search size={15} aria-hidden="true" />
              <input type="text" aria-label="Find a model" placeholder="Find a model" value={query}
                onChange={({ currentTarget }) => setQuery(currentTarget.value)} />
              {query !== "" && (
                <button type="button" aria-label="Clear search" onClick={() => setQuery("")}><X size={16} aria-hidden="true" /></button>
              )}
            </div>
          </div>
          {group("Available to download", lists[list].filter((model) => !model.installed))}
          {group("Installed", lists[list].filter((model) => model.installed))}
          {shown.length === 0 && (
            <p className="models-status">No matches. <button type="button" className="link-btn" onClick={() => setQuery("")}>Clear search</button></p>
          )}
        </>
      )}

      <Confirm open={deleting !== undefined} setOpen={(isOpen) => { if (!isOpen) setDeleting(undefined); }}
        title={`Delete ${deleting?.name ?? "this model"}?`} action="Delete model"
        confirm={() => {
          if (!deleting) return;
          const { id, name, size } = deleting;
          run(api.deleteModels(id).then(() => setNotice(`${name} deleted. ${fileSize(size)} freed.`)));
        }}>
        This frees {fileSize(deleting?.size ?? 0)} on this device. Your meetings and notes stay as they are. You can download the model again.
      </Confirm>
    </div>
  );
}

/** Whether the element is scrolled out of its settings page, so its control needs showing elsewhere. */
function useOutOfView(target: HTMLElement | null) {
  const [hidden, setHidden] = useState(false);
  useEffect(() => {
    if (!target) {
      setHidden(false);
      return;
    }
    const observer = new IntersectionObserver(([entry]) => setHidden(entry ? !entry.isIntersecting : false),
      { root: target.closest(".dbody") });
    observer.observe(target);
    return () => observer.disconnect();
  }, [target]);
  return hidden;
}

/** Every app on a Mac pastes with ⌘V. */
const pasteChoices: readonly { value: PasteWith; label: string }[] = isMac
  ? [
    { value: "ctrlV", label: "⌘V" },
    { value: "copyOnly", label: "Copy only" },
  ]
  : [
    { value: "ctrlV", label: "Ctrl+V" },
    { value: "ctrlShiftV", label: "Ctrl+Shift+V" },
    { value: "shiftInsert", label: "Shift+Insert" },
    { value: "copyOnly", label: "Copy only" },
  ];

/** The choice that shows `value`. One this platform does not offer, such as
 * from settings copied to a Mac, pastes like the first. */
const pasteChoice = (value: PasteWith) =>
  (pasteChoices.find((choice) => choice.value === value) ?? pasteChoices[0]!).value;

/** Minutes unused before the speech model unloads; `null` keeps it loaded. */
const unloadChoices: readonly { minutes: number | null; label: string }[] = [
  { minutes: null, label: "Always" },
  { minutes: 5, label: "Unload after 5 minutes" },
  { minutes: 30, label: "Unload after 30 minutes" },
];

function DictationPage({ settings, change, run, openModes }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
  run: Run;
  openModes: () => void;
}) {
  const { dictation } = settings;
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

      <div className="settings-group">Pasting</div>
      <div className="field">
        <div>
          <strong>Paste key</strong>
          <small>{isMac
            ? "“Copy only” leaves text on the clipboard. To press ⌘V, allow Monday in System Settings → Privacy & Security → Accessibility."
            : "Most terminals need Ctrl+Shift+V. “Copy only” leaves text on the clipboard."}</small>
        </div>
        <select aria-label="Paste key" value={pasteChoice(dictation.pasteWith)}
          onChange={({ currentTarget }) => change({ kind: "pasteWith", with: currentTarget.value as PasteWith })}>
          {pasteChoices.map((choice) => <option key={choice.value} value={choice.value}>{choice.label}</option>)}
        </select>
      </div>
      <PasteAppsSection pasteWith={dictation.pasteWith} pasteApps={dictation.pasteApps}
        change={change} />
      <div className="field">
        <div>
          <strong>Add a space</strong>
          <small>Adds a space after dictated text.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Add a space"
          aria-checked={dictation.pasteSpace}
          onClick={() => change({ kind: "pasteSpace", on: !dictation.pasteSpace })} />
      </div>
      <div className="field">
        <div>
          <strong>Press Enter after pasting</strong>
          <small>{copyOnly ? "Off with “Copy only”." : "Presses Enter in the active app, such as to send a chat message."}</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Press Enter after pasting"
          aria-checked={dictation.pasteEnter && !copyOnly} disabled={copyOnly}
          onClick={() => change({ kind: "pasteEnter", on: !dictation.pasteEnter })} />
      </div>

      <div className="settings-group">While you speak</div>
      <div className="field">
        <div>
          <strong>Show the overlay</strong>
          <small>Shows status while dictating. Errors still appear when off.</small>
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
          <strong>Record dictation in meetings</strong>
          <small>Includes dictated speech in the meeting transcript, labelled as dictation. Does not mute you in your call app.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Record dictation in meetings"
          aria-checked={dictation.recordInMeeting}
          onClick={() => change({ kind: "recordDictationInMeeting", on: !dictation.recordInMeeting })} />
      </div>

      <ModesSection dictation={dictation} change={change} openModes={openModes} />

      <div className="settings-group">Memory</div>
      <div className="field">
        <div>
          <strong>Keep the speech model loaded</strong>
          <small>Unloads after inactivity to free memory (takes ~1.5 s to reload).</small>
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
  const [withKey, setWithKey] = useState<PasteWith>(
    pasteChoice(pasteWith) !== "ctrlV" ? "ctrlV" : isMac ? "copyOnly" : "ctrlShiftV");

  return (
    <div className="field paste-apps-field">
      <div>
        <strong>Paste key per app</strong>
        <small>{isMac
          ? "Only copy, or only paste, in specific apps."
          : "Overrides the paste key for specific apps."}</small>
      </div>
      <div className="paste-apps">
        {pasteApps.length > 0 && (
          <ul className="paste-app-list" aria-label="Per-app paste overrides">
            {pasteApps.map((entry) => (
              <li key={entry.app}>
                <span className="paste-app-name">{entry.app}</span>
                <select aria-label={`Paste key for ${entry.app}`} value={pasteChoice(entry.with)}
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
          <AppPicker app={app} setApp={setApp} taken={pasteApps.map((entry) => entry.app)} />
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

/** The modes themselves are on the Dictation page. Here is what they share. */
function ModesSection({ dictation, change, openModes }: {
  dictation: Overview["settings"]["dictation"];
  change: (change: SettingChange) => void;
  openModes: () => void;
}) {
  return (
    <>
      <div className="settings-group">Modes</div>
      <div className="field">
        <div>
          <strong>Your modes</strong>
          <small>
            {dictation.modes.map(({ mode }) => mode.name).join(", ")}. A mode sets how your words are cleaned up and written, with which models, and in which apps.
          </small>
        </div>
        <button type="button" className="btn" onClick={openModes}>Open modes</button>
      </div>
      <div className="field">
        <div>
          <strong>Keep the mode I pick</strong>
          <small>Keeps a mode you switch to for that app until you pick another or Monday quits.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Keep the mode I pick"
          aria-checked={dictation.keepPicked}
          onClick={() => change({ kind: "keepPickedMode", on: !dictation.keepPicked })} />
      </div>
    </>
  );
}

function ProvidersPage({ settings, mobile, change, run }: {
  settings: NotesPreferences;
  mobile: boolean;
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const { list, checking, failed } = useHarnesses(!mobile);
  const savedUrl = settings.ollamaUrl;
  const [url, setUrl] = useState(savedUrl ?? "");
  useEffect(() => setUrl(savedUrl ?? ""), [savedUrl]);
  const { result, loading, reload } = useOllamaConnection(savedUrl);

  const trimmedUrl = url.trim();
  const normalizedUrl = normalizeOllamaUrl(url, mobile);
  const urlDirty = normalizedUrl !== savedUrl;
  const connected = savedUrl !== null && result !== undefined && "models" in result;
  const models = connected ? result.models : [];
  const buttonLabel = urlDirty
    ? (normalizedUrl === null ? "Clear" : "Connect")
    : (savedUrl === null ? "Connect" : "Refresh");
  const buttonDisabled = !urlDirty && (savedUrl === null || loading);

  function commitUrl() {
    if (urlDirty) change({ kind: "ollamaUrl", url: trimmedUrl });
  }

  function submit() {
    if (urlDirty) change({ kind: "ollamaUrl", url: trimmedUrl });
    else if (savedUrl !== null) reload();
  }

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Providers</h3>
          <div className="sub">Language model providers for dictation, command mode and meeting notes.</div>
        </div>
      </div>

      <div className="field provider-field">
        <div>
          <strong>Ollama</strong>
          <small>
            {savedUrl === null
              ? "Enter an Ollama server address to load its models."
              : loading
                ? "Looking for Ollama models…"
                : connected
                  ? models.length === 0
                    ? <>No models installed. Run <code>ollama pull</code>, then refresh.</>
                    : `${models.length} ${models.length === 1 ? "model" : "models"} available.`
                  : "Server address for local or remote Ollama models."}
          </small>
          <form className="ollama-url-form" onSubmit={(event) => { event.preventDefault(); submit(); }}>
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
          {savedUrl !== null && result && "error" in result && (
            <p className="setting-problem" role="alert">{result.error}</p>
          )}
        </div>
      </div>

      {!mobile && (
        <>
          <div className="settings-group">Accounts</div>
          {list.map((harness) => (
            <div key={harness.id} className="field provider-field">
              <div>
                <strong>{harness.name}</strong>
                <small>{readinessText(harness.readiness)} · Text goes to {harness.company}</small>
                {harness.keepsCopy && <small>{keepsCopyNotice("each text")}</small>}
                {harness.readiness.kind !== "ready" && <NotReady harness={harness} run={run} />}
              </div>
            </div>
          ))}
          {list.length === 0 && (
            <div className="field">
              <div>
                <strong>Claude, Codex and Gemini</strong>
                <small role="status">{failed ?? "Looking for them…"}</small>
              </div>
              {failed !== null && <button type="button" className="btn" disabled={checking} onClick={checkHarnesses}>Check again</button>}
            </div>
          )}
        </>
      )}
    </>
  );
}

function NotesPage({ settings, change }: {
  settings: NotesPreferences;
  change: (change: SettingChange) => void;
}) {
  const autoNotes = canAutoWriteNotes(settings);

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Meeting notes</h3>
          <div className="sub">How meeting notes are written. Choose the language model in New meeting, or in each meeting’s summary.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Write notes automatically</strong>
          <small>Runs when a recording stops (local Ollama only). Cloud providers only send when you ask.</small>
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

const DEFAULT_OLLAMA_URL = "http://localhost:11434";

function normalizeOllamaUrl(raw: string, mobile: boolean): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return mobile ? null : DEFAULT_OLLAMA_URL;
  return trimmed.includes("://") ? trimmed : `http://${trimmed}`;
}

function useOllamaConnection(savedUrl: string | null) {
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

  return {
    result,
    loading: savedUrl !== null && result === undefined,
    reload: () => setRefresh((count) => count + 1),
  };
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

function ShortcutsPage({ settings, change, run }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const { capturing, problem } = useShortcutCapture(settings, run);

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

      <div className="settings-group">Meetings</div>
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
          <strong>Change mode</strong>
          <small>While you dictate, shows the modes. Press it again to move down the list.</small>
        </div>
        <ShortcutControl which="changeMode" name="change mode" setting={settings.changeMode} mode={mode}
          canConfigure={settings.canConfigureShortcuts} configure={configure} portalId="change-mode"
          command="change-mode" problem={capturing === "changeMode" ? problem : undefined} run={run} change={change} />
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

function StoragePage({ settings, appearance, updateAppearance, reading, updateReading, change, run }: {
  settings: Overview["settings"];
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
  change: (change: SettingChange) => void;
  run: Run;
}) {
  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Storage</h3>
          <div className="sub">Where meetings and automatic Markdown exports live, and settings backups.</div>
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

      <SettingsTransferSection
        appearance={appearance}
        updateAppearance={updateAppearance}
        reading={reading}
        updateReading={updateReading}
      />
    </>
  );
}

function PerformancePage({ releaseWindowMemory, change }: {
  releaseWindowMemory: boolean;
  change: (change: SettingChange) => void;
}) {
  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Performance</h3>
          <div className="sub">Keep Monday lighter on your computer when it is in the background.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Release window memory when closed</strong>
          <small>Frees the window's browser memory when you close Monday to the tray. Reopening the window takes a brief moment.</small>
        </div>
        <button type="button" className="toggle" role="switch"
          aria-label="Release window memory when closed"
          aria-checked={releaseWindowMemory}
          onClick={() => change({ kind: "releaseWindowMemory", on: !releaseWindowMemory })} />
      </div>
    </>
  );
}

/** Monday's version, and checking for a newer one (ARCHITECTURE D28). Desktop only. */
function UpdatesPage({ update, checkUpdates, change, run }: {
  update: Update;
  checkUpdates: boolean;
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const { status } = update;
  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Updates</h3>
          <div className="sub">This is Monday {update.version}.</div>
        </div>
      </div>

      {!update.supported ? (
        <div className="field">
          <div>
            <strong>Updates</strong>
            <small>This copy of Monday cannot update itself. Only the Windows installer and the Linux AppImage can. Download a new version from the releases page, or build it again.</small>
          </div>
          <button type="button" className="btn" onClick={() => run(api.openReleases())}>Releases page</button>
        </div>
      ) : (
        <>
          <div className="field">
            <div>
              <strong>Check for updates</strong>
              <small>Once a day, Monday asks GitHub whether a new version is out. Nothing installs until you choose Update.</small>
            </div>
            <button type="button" className="toggle" role="switch"
              aria-label="Check for updates"
              aria-checked={checkUpdates}
              onClick={() => change({ kind: "checkUpdates", on: !checkUpdates })} />
          </div>

          <div className="field">
            <div>
              <strong>{updateHeading(status)}</strong>
              {status.kind === "ready" && !update.canRestart && (
                <small>You can restart when the recording or work under way is done.</small>
              )}
              {(status.kind === "checkFailed" || status.kind === "installFailed") && (
                <p className="setting-problem">{status.error}</p>
              )}
            </div>
            <div className="field-ctl">
              {(status.kind === "available" || status.kind === "installFailed") && (
                <button type="button" className="btn" onClick={() => run(api.installUpdate())}>
                  {status.kind === "available" ? "Update" : "Try again"}
                </button>
              )}
              {status.kind === "ready" && (
                <button type="button" className="btn" disabled={!update.canRestart} onClick={() => run(api.installUpdate())}>Restart now</button>
              )}
              {status.kind === "installFailed" && (
                <button type="button" className="btn ghost" onClick={() => run(api.openReleases())}>Download page</button>
              )}
              {(status.kind === "unchecked" || status.kind === "checking" || status.kind === "upToDate" || status.kind === "checkFailed") && (
                <button type="button" className="btn" disabled={status.kind === "checking"} onClick={() => run(api.checkForUpdates())}>Check now</button>
              )}
            </div>
          </div>
        </>
      )}
    </>
  );
}

function updateHeading(status: Update["status"]): string {
  switch (status.kind) {
    case "unchecked": return "Not checked yet";
    case "checking": return "Checking for updates…";
    case "upToDate": return "Monday is up to date";
    case "available": return `Monday ${status.version} is available`;
    case "downloading": return status.percent === null ? `Downloading Monday ${status.version}` : `Downloading Monday ${status.version}: ${status.percent}%`;
    case "ready": return `Monday ${status.version} is ready to install`;
    case "installing": return `Installing Monday ${status.version}…`;
    case "checkFailed": return "Could not check for updates";
    case "installFailed": return `The update to Monday ${status.version} failed`;
  }
}
