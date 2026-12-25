import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { CalendarDays, FileText, Mic, PanelLeft, PanelRight, Plus, Settings as SettingsIcon, Users } from "lucide-react";
import { MondayMark } from "./MondayMark";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { api, on } from "./api";
import { handleBack } from "./back";
import type { Detail, Found, Hit, Models, Overview, People, SpeechModel, Update } from "./bindings";
import { CalendarArea, CalendarSidebar, HomeCalendarSection, RecordedDay, UpNextButton } from "./Calendar";
import { useCalendar } from "./useCalendar";
import { DictationArea, DictationStrip } from "./Dictation";
import { Confirm } from "./Confirm";
import { ImportStrip, isImportRunning } from "./Import";
import { Library, type Result } from "./Library";
import { MeetingPane, meetingPanels } from "./MeetingPane";
import { flushNotes, giveDraftTo } from "./myNotes";
import { defaultPanels, loadPanels, savePanels, viewPanels, type PanelPrefs } from "./panels";
import { findPerson, PeopleArea } from "./People";
import { Prepare, shownKeys } from "./Prepare";
import { applyReadingPrefs, loadReadingPrefs, saveReadingPrefs, type ReadingPrefs } from "./reading";
import { applyAppearance, loadAppearancePrefs, ownLook, resolveActiveScheme, saveAppearancePrefs, type AppearancePrefs } from "./theme";
import { readUserCss, useUserCss } from "./themes";
import { RecordingStrip } from "./Recording";
import { SettingsDialog, type SettingsTab } from "./SettingsDialog";
import { WelcomeSetup } from "./WelcomeSetup";
import { MainBar, ShellContext, ThemeButton, useDrawerFocus, useFrame, useSwipe, useSwipeHint, type Mode, type Pane, type Panel } from "./shell";
import type { Panels } from "./SidePanel";
import { fileSize, percent, speechModel } from "./text";

const noHits: readonly Hit[] = [];
const noNotes: readonly string[] = [];
const nothingFound: Found = { terms: [], meetings: [] };

/** A search's results, with the text and tag they are for. */
type Search = { query: string; tag: string | null; found: Found };

const modes: readonly { id: Mode; label: string; icon: ReactNode }[] = [
  { id: "meetings", label: "Meetings", icon: <FileText size={18} aria-hidden="true" /> },
  { id: "dictation", label: "Dictation", icon: <Mic size={18} aria-hidden="true" /> },
  { id: "people", label: "People", icon: <Users size={18} aria-hidden="true" /> },
  { id: "calendar", label: "Calendar", icon: <CalendarDays size={18} aria-hidden="true" /> },
];
const modeLabel = (mode: Mode) => modes.find(({ id }) => id === mode)?.label ?? "";

const modeKey = "monday.area";

/** The mode used last. The first time, Meetings. */
function loadMode(): Mode {
  try {
    const saved = localStorage.getItem(modeKey);
    return modes.find(({ id }) => id === saved)?.id ?? "meetings";
  } catch {
    return "meetings";
  }
}

/** Where a link to another mode was followed from. */
type Place = { mode: Mode; pane: Pane; meeting: number | null; playAt: number | null };

/** What takes Escape before the sidebars do. */
const overlays = '[role="dialog"], [role="alertdialog"], [role="menu"]';

export function App() {
  const overview = useOverview();
  const [reading, setReading] = useState<ReadingPrefs>(loadReadingPrefs);
  const [appearance, setAppearance] = useState<AppearancePrefs>(loadAppearancePrefs);
  const [previewAppearance, setPreviewAppearance] = useState<AppearancePrefs | null>(null);
  const effectiveAppearance = previewAppearance ?? appearance;
  const [dark, setDark] = useState(() => resolveActiveScheme(effectiveAppearance) === "dark");
  const updateAppearance = useCallback((patch: Partial<AppearancePrefs>) => setAppearance((prev) => ({ ...prev, ...patch })), []);
  const updatePreviewAppearance = useCallback((patch: Partial<AppearancePrefs>) => {
    setPreviewAppearance((prev) => ({ ...(prev ?? appearance), ...patch }));
  }, [appearance]);
  const switchTheme = useCallback(() => updateAppearance({ mode: dark ? "light" : "dark" }), [dark, updateAppearance]);
  const [query, setQuery] = useState("");
  // The tag the list is kept to, like a folder.
  const [tag, setTag] = useState<string | null>(null);
  const [found, setFound] = useState<Search>({ query: "", tag: null, found: nothingFound });
  const [detail, setDetail] = useState<Detail>();
  const [active, setActive] = useState<number>();
  const [settingsOpen, setSettingsOpen] = useState(() => {
    const params = new URLSearchParams(window.location.search);
    if (!params.has("settings")) return false;
    window.history.replaceState(null, "", window.location.pathname);
    return true;
  });
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  const settingsDirty = useRef(false);
  const setSettingsDirty = useCallback((dirty: boolean) => { settingsDirty.current = dirty; }, []);
  const [welcomeManual, setWelcomeManual] = useState(false);
  const [mode, setMode] = useState<Mode>(loadMode);
  const frame = useFrame();
  const { layout } = frame;
  const [pane, setPane] = useState<Pane>("main");
  const [panelPrefs, setPanelPrefs] = useState<PanelPrefs>(loadPanels);
  useEffect(() => savePanels(panelPrefs), [panelPrefs]);
  const [below, setBelow] = useState(false);
  // The places links led away from, newest last.
  const [trail, setTrail] = useState<readonly Place[]>([]);
  const [hint, hideHint] = useSwipeHint();
  useDrawerFocus(layout, pane);
  // Everyone named when labelling speakers, and the person chosen in People.
  const [people, setPeople] = useState<People>();
  const [person, setPerson] = useState<string | null>(null);
  // The list is kept to meetings with speakers to name, and they open on Speakers.
  const [toName, setToName] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean }>();
  const [confirmCancelImport, setConfirmCancelImport] = useState(false);
  const importTask = overview?.import;
  const importing = isImportRunning(importTask);
  useEffect(() => {
    if (!importing) setConfirmCancelImport(false);
  }, [importing]);
  const searchRef = useRef<HTMLInputElement>(null);
  // Counts the requests to focus search. The field may be hidden until the next render.
  const [searchFocus, setSearchFocus] = useState(0);

  useEffect(() => {
    try {
      localStorage.setItem(modeKey, mode);
    } catch {
      // Remembering the mode is a convenience.
    }
  }, [mode]);

  const updateReading = useCallback((patch: Partial<ReadingPrefs>) => setReading((prev) => ({ ...prev, ...patch })), []);

  useEffect(() => {
    saveReadingPrefs(reading);
    applyReadingPrefs(reading);
  }, [reading]);

  useEffect(() => {
    saveAppearancePrefs(appearance);
  }, [appearance]);

  const userCss = useUserCss();
  // Before the paint, and before the Appearance page measures the colours.
  useLayoutEffect(() => {
    const sync = () => {
      const scheme = resolveActiveScheme(effectiveAppearance);
      applyAppearance(effectiveAppearance, scheme, userCss);
      setDark(scheme === "dark");
    };
    sync();
    if (effectiveAppearance.mode !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, [effectiveAppearance, userCss]);

  // The tray can ask for Settings while they are open. They then stay on the
  // page the person is on, so an unsaved template is not lost.
  const settingsShown = useRef(false);
  useEffect(() => { settingsShown.current = settingsOpen; }, [settingsOpen]);
  const openSettings = useCallback((tab: SettingsTab | null = null) => {
    if (settingsShown.current) return;
    setSettingsTab(tab);
    setSettingsOpen(true);
  }, []);

  const run = useCallback((request: Promise<unknown>) => {
    request.catch((error: unknown) => setMessage({ text: error instanceof Error ? error.message : String(error), error: true }));
  }, []);
  const say = useCallback((text: string) => setMessage({ text, error: false }), []);

  const openImportedMeeting = useCallback((meeting: number) => {
    setMode("meetings");
    setPane("main");
    setActive(undefined);
    run(api.select(meeting).then(() => api.dismissImport()));
  }, [run]);
  // Good news clears itself. A problem waits to be read.
  useEffect(() => {
    if (!message || message.error) return;
    const clear = setTimeout(() => setMessage(undefined), 6000);
    return () => clearTimeout(clear);
  }, [message]);

  useEffect(() => {
    const listeners = [
      on("drag", setDragging),
      on("open-settings", () => openSettings()),
      on("reset-appearance", () => updateAppearance(ownLook)),
      on("flush-before-close", (seq) => void flushNotes().then((ok) => {
        if (ok && !settingsDirty.current) void api.confirmClose(seq);
      })),
    ];
    if (typeof api.windowReady === "function") {
      void Promise.all(listeners.map(({ ready }) => ready)).then(() => void api.windowReady());
    }
    return () => listeners.forEach(({ stop }) => stop());
  }, [openSettings, updateAppearance]);

  // The person edits their themes and snippets in another app, so read them again on the way back.
  useEffect(() => {
    const read = () => run(readUserCss());
    read();
    window.addEventListener("focus", read);
    return () => window.removeEventListener("focus", read);
  }, [run]);

  // Ctrl+K / Cmd+K focuses meeting search; Ctrl+, / Cmd+, opens Settings, unless a dialog is open.
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      if (event.key.toLowerCase() === "k") {
        event.preventDefault();
        setMode("meetings");
        setPane("list");
        setPanelPrefs((prefs) => ({ ...prefs, left: true }));
        setSearchFocus((count) => count + 1);
      } else if (event.key === ",") {
        event.preventDefault();
        openSettings();
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openSettings]);
  // After the render that shows the list, so the field can take focus.
  useLayoutEffect(() => {
    if (searchFocus === 0) return;
    searchRef.current?.focus();
    searchRef.current?.select();
  }, [searchFocus]);

  const shown = overview?.shown ?? null;
  const revision = overview?.revision;
  useEffect(() => {
    if (shown === null) return setDetail(undefined);
    let current = true;
    run(api.detail(shown).then((loaded) => { if (current) setDetail(loaded ?? undefined); }));
    return () => { current = false; };
  }, [shown, revision, run]);

  useEffect(() => {
    const wanted = query.trim();
    if (!wanted && tag === null) return setFound({ query: "", tag: null, found: nothingFound });
    let current = true;
    run(api.search(wanted, tag).then((result) => { if (current) setFound({ query: wanted, tag, found: result }); }));
    return () => { current = false; };
  }, [query, tag, revision, run]);

  useEffect(() => {
    let current = true;
    run(api.people().then((loaded) => { if (current) setPeople(loaded); }));
    return () => { current = false; };
  }, [revision, run]);

  // A tag that no meeting has any more stops keeping the list to it.
  const tags = overview?.tags;
  useEffect(() => {
    if (tag !== null && tags && !tags.some(({ name }) => name.toLowerCase() === tag.toLowerCase())) setTag(null);
  }, [tag, tags]);

  const allResults = useMemo(() => find(overview, found), [overview, found]);
  const unnamedMeetings = people?.unnamedMeetings;
  const results = useMemo(() => toName && unnamedMeetings
    ? allResults.filter(({ meeting }) => unnamedMeetings.includes(meeting.id))
    : allResults, [allResults, toName, unnamedMeetings]);
  const shownResult = results.find(({ meeting }) => meeting.id === shown);
  const hits = shownResult?.hits ?? noHits;
  const otherMatchCount = results.filter(({ meeting, hits: mHits, notes }) =>
    meeting.id !== shown && (mHits.length > 0 || notes.length > 0)).length;

  // A new search jumps to its first match in the meeting already open.
  // Opening another meeting sets its own line.
  const searched = useRef("");
  useEffect(() => {
    if (searched.current === found.query) return;
    searched.current = found.query;
    setActive(hits[0]?.segment);
  }, [found.query, hits]);

  const isViewingLive = overview !== undefined && overview.recording !== null && shown === overview.recording.meeting;

  // Only the desktop app dictates or reads calendars.
  const desktop = !overview?.settings.mobile;
  const visibleModes = desktop ? modes : modes.filter(({ id }) => id !== "dictation");
  const activeMode: Mode = !desktop && mode === "dictation" ? "meetings" : mode;
  useEffect(() => {
    if (overview?.settings.mobile && mode === "dictation") setMode("meetings");
  }, [overview?.settings.mobile, mode]);

  // A recording that starts while the next meeting is being prepared takes its title and notes.
  const recordingMeeting = overview?.recording?.meeting ?? null;
  const before = useRef<{ recording: number | null; preparing: boolean } | null>(null);
  useEffect(() => {
    if (!overview) return;
    const was = before.current;
    before.current = { recording: recordingMeeting, preparing: shown === null && activeMode === "meetings" };
    if (was?.preparing && was.recording === null && recordingMeeting !== null) run(giveDraftTo(recordingMeeting));
  }, [overview, recordingMeeting, shown, activeMode, run]);

  const cal = useCalendar({
    overview,
    desktop,
    active: desktop && activeMode === "calendar",
    onShowCalendar: () => follow("calendar"),
    onShowMeetings: () => {
      setActive(undefined);
      follow("meetings");
    },
    onStartRecording: (title, eventId) => {
      run(api.startRecordingForEvent(title, eventId));
    },
  });

  // Keeps the latest playback position so Back can return to it paused.
  const playAtRef = useRef<{ meeting: number; at: number } | null>(null);
  const playhead = overview?.playhead ?? null;
  useEffect(() => {
    if (!playhead) {
      playAtRef.current = null;
      return;
    }
    if (playhead.example) {
      playAtRef.current = playhead.example.returnTo !== null
        ? { meeting: playhead.meeting, at: playhead.example.returnTo }
        : null;
      return;
    }
    playAtRef.current = { meeting: playhead.meeting, at: playhead.at };
    if (!playhead.playing) return;
    return on("playhead", (moved) => { playAtRef.current = { meeting: playhead.meeting, at: moved }; }).stop;
  }, [playhead]);

  /** Goes to a mode through a link, which Back undoes. */
  function follow(to: Mode, at: Pane = "main") {
    if (!desktop && to === "dictation") return;
    if (to !== activeMode) {
      const playAt = activeMode === "meetings" && shown !== null && playAtRef.current?.meeting === shown
        ? playAtRef.current.at
        : null;
      setTrail((places) => [...places.slice(-9), { mode: activeMode, pane: pane === "list" ? "main" : pane, meeting: shown, playAt }]);
    }
    setMode(to);
    setPane(at);
  }

  function goBack() {
    const place = trail.at(-1);
    if (!place) return false;
    setTrail(trail.slice(0, -1));
    setMode(place.mode);
    setPane(place.pane);
    if (place.mode === "meetings") {
      const restorePlayback = () => (place.meeting !== null && place.playAt !== null
        ? api.seek(place.meeting, place.playAt, false)
        : undefined);
      if (place.meeting !== shown) {
        setActive(undefined);
        run(api.select(place.meeting).then(restorePlayback));
      } else {
        const restoring = restorePlayback();
        if (restoring) run(restoring);
      }
    }
    return true;
  }

  // Android's Back closes what is over a phone's main area, then goes back along the links followed.
  const stepBack = useRef((): boolean => false);
  stepBack.current = () => {
    if (layout !== "phone" || pane === "main") return goBack();
    setPane("main");
    return true;
  };
  useEffect(() => {
    window.__mondayBack = () => handleBack(() => stepBack.current());
    return () => { delete window.__mondayBack; };
  }, []);

  /** Closes a side of a wide window, and leaves focus on the button that opens it again. */
  function closeSide(side: "left" | "right") {
    setPanelPrefs((prefs) => ({ ...prefs, [side]: false }));
    requestAnimationFrame(() => document.querySelector<HTMLElement>(`.mode:not([hidden]) [data-toggles="${side}"], .ribbon [data-toggles="${side}"]`)?.focus());
  }

  // Escape closes a phone's drawer, or the panel it is pressed in.
  const closeFrom = useRef((_: Element | null): boolean => false);
  closeFrom.current = (focused) => {
    if (layout === "phone") {
      if (pane === "main") return false;
      setPane("main");
      return true;
    }
    const panel = layout === "wide" && focused?.closest<HTMLElement>(".panel");
    if (!panel) return false;
    closeSide(panel.dataset.side === "left" ? "left" : "right");
    return true;
  };
  useEffect(() => {
    // A dialog or menu that takes this Escape may be gone before it gets here.
    let taken = false;
    const look = (event: KeyboardEvent) => {
      if (event.key === "Escape") taken = document.querySelector(overlays) !== null;
    };
    const close = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || taken) return;
      if (closeFrom.current(event.target instanceof Element ? event.target : null)) event.preventDefault();
    };
    window.addEventListener("keydown", look, true);
    window.addEventListener("keydown", close);
    return () => {
      window.removeEventListener("keydown", look, true);
      window.removeEventListener("keydown", close);
    };
  }, []);

  const detailShown = detail !== undefined && detail.meeting.id === shown;
  const hasPanels = activeMode === "meetings" && detailShown;
  // On a phone, swiping moves along a row: the sidebar, the main area, then the panels.
  const swipe = useSwipe(layout === "phone", (direction) => {
    hideHint();
    const right = pane === "transcript" || pane === "speakers";
    if (direction === "right") setPane(right && !below ? "main" : "list");
    else if (pane === "list") setPane("main");
    else if (pane === "main" && hasPanels) setPane(panelPrefs.front);
  });

  if (!overview) return null;
  const isRecording = overview.recording !== null;

  function open(meeting: number) {
    const hit = results.find((result) => result.meeting.id === meeting)?.hits[0]?.segment;
    // A search result shows its line. On a phone or in a compact window that is the transcript.
    if (hit !== undefined) showPanel("transcript");
    else setPane("main");
    // The meeting already open comes back where it was.
    if (meeting === shown) return;
    setActive(hit);
    run(api.select(meeting));
  }

  /** Opens a meeting from another mode, at one of its lines if given. */
  function openAt(meeting: number, segment?: number) {
    follow("meetings");
    setActive(segment);
    if (segment !== undefined) showPanel("transcript");
    if (meeting !== shown) run(api.select(meeting));
  }

  function showPanel(panel: Panel) {
    setPanelPrefs((prefs) => ({ ...prefs, front: panel, ...(layout === "wide" ? { [prefs.side[panel]]: true } : {}) }));
    if (layout !== "wide") setPane(panel);
  }

  function search(next: string) {
    setQuery(next);
    if (next.trim()) setPane("list");
  }

  const banners = (
    <div className="banners" aria-live="polite">
      {overview.problems[0] !== undefined && (
        <div className="banner problem">
          <span>
            {overview.problems[0]}
            {overview.problems.length > 1 && <small> and {overview.problems.length - 1} earlier</small>}
          </span>
          <button type="button" className="btn" onClick={() => run(api.dismissProblems())}>Dismiss</button>
        </div>
      )}
      {message !== undefined && (
        <div className={message.error ? "banner problem" : "banner"}>
          <span>{message.text}</span>
          <button type="button" className="btn" onClick={() => setMessage(undefined)}>Dismiss</button>
        </div>
      )}
      <ModelBanner models={overview.models} download={(speech) => run(api.downloadModels(speech))} />
      {overview.update.banner && <UpdateBanner update={overview.update} run={run} />}
    </div>
  );

  const openLive = () => {
    if (!overview.recording) return;
    setActive(undefined);
    follow("meetings");
    run(api.select(overview.recording.meeting));
  };
  const closeMeeting = () => {
    setActive(undefined);
    setPane("main");
    run(api.select(null));
  };
  const startRecording = (title: string) => {
    setActive(undefined);
    setMode("meetings");
    setPane("main");
    run(title ? api.startRecordingForEvent(title, null) : api.startRecording());
  };
  const importActions = overview.import ? {
    task: overview.import,
    cancel: () => setConfirmCancelImport(true),
    retry: () => run(api.retryImport()),
    choose: () => run(api.chooseImport()),
    dismiss: () => run(api.dismissImport()),
    openMeeting: openImportedMeeting,
  } : null;

  const preparing = activeMode === "meetings" && shown === null;
  const onLive = activeMode === "meetings" && isViewingLive;
  const canRecord = overview.models.ready && !overview.starting;
  const recordKeys = shownKeys(overview.settings, "record");

  // The left sidebar holds a mode's list and any panels moved there.
  const view = viewPanels(detailShown ? meetingPanels(detail, isViewingLive) : [], panelPrefs, frame, pane);
  const rightPanels = view.has.some((panel) => panelPrefs.side[panel] === "right");
  const widest = Math.max(250, window.innerWidth - 48 - (panelPrefs.left ? 300 : 0) - 340);
  const rightWidth = Math.min(widest, panelPrefs.width ?? Math.round(Math.min(360, Math.max(250, window.innerWidth * 0.28))));
  /** A drawer is over a phone's main area. */
  const covered = layout === "phone" && pane !== "main" && (pane === "list" || (!below && !frame.sideways && view.shown.length > 0));
  const panels: Panels = {
    view,
    prefs: panelPrefs,
    below,
    setBelow,
    show: showPanel,
    hide: (panel) => (layout === "wide" ? closeSide(panelPrefs.side[panel]) : setPane("main")),
    move: (panel, side) => setPanelPrefs((prefs) => ({ ...prefs, side: { ...prefs.side, [panel]: side }, front: panel, [side]: true })),
    reset: () => setPanelPrefs({ ...defaultPanels, front: panelPrefs.front }),
    width: {
      now: rightWidth, min: 250, max: widest,
      set: (width) => setPanelPrefs((prefs) => ({ ...prefs, width })),
    },
  };

  const last = trail.at(-1);
  const back = last && { label: modeLabel(last.mode), go: goBack };
  const recordButton = !isRecording && !preparing && (
    <button type="button" className="btn ghost idle" aria-label="Record"
      title={recordKeys ? `Start recording (${recordKeys})` : "Start recording"} disabled={!canRecord}
      onClick={() => startRecording("")}>
      <span className="rdot" aria-hidden="true" />
      <span className="more">Record</span>
    </button>
  );
  const upNext = cal.configured && activeMode !== "calendar" && !preparing && layout !== "phone" && (
    <UpNextButton
      events={cal.todayEvents}
      todayIso={cal.todayIso}
      sourceLabel={overview.settings.calendar.sourceLabel ?? "Calendar"}
      isRecording={isRecording}
      onLive={onLive}
      canStart={canRecord}
      onStartEvent={cal.startRecordingForEvent}
      onJumpEvent={cal.jumpToEvent}
      onOpenCalendar={cal.openToday}
      onOpenLive={openLive}
    />
  );
  const meetingState = shown === null ? "New meeting" : isViewingLive ? "Recording"
    : !detailShown || detail.meeting.state.kind === "ready" ? "Note" : "Processing";
  const meetingCrumb = layout === "wide" ? `Meetings / ${meetingState}` : meetingState;
  const meetingAreas = [
    { pane: "list" as const, label: "Meetings" },
    { pane: "main" as const, label: "Note" },
    ...view.has.map((panel) => ({ pane: panel, label: panel === "transcript" ? "Transcript" : "Speakers" })),
  ];
  const left = { "data-left": panelPrefs.left || undefined };

  return (
    <ShellContext value={{ ...frame, pane, setPane, covered, openSettings, dark, switchTheme, swipeHint: hint, hideSwipeHint: hideHint }}>
      <Tabs className="shell" data-layout={layout} data-sideways={frame.sideways || undefined} data-pane={pane}
        orientation={layout === "phone" ? "horizontal" : "vertical"} value={activeMode}
        onValueChange={(value) => {
          if (!value) return;
          setMode(value);
          setPane("main");
          setTrail([]);
        }}>
        <nav className="ribbon" aria-label="Monday" inert={covered}>
          {layout === "wide" && (
            <button type="button" className="icon-btn" data-toggles="left" aria-expanded={panelPrefs.left}
              aria-label={panelPrefs.left ? "Hide left sidebar" : "Show left sidebar"}
              title={panelPrefs.left ? "Hide left sidebar" : "Show left sidebar"}
              onClick={() => setPanelPrefs((prefs) => ({ ...prefs, left: !prefs.left }))}>
              <PanelLeft size={18} aria-hidden="true" />
            </button>
          )}
          <TabsList className="modes" aria-label="Modes">
            {visibleModes.map(({ id, label, icon }) => (
              <TabsTab key={id} className="mode-tab" value={id} title={layout === "phone" ? undefined : label}>
                <span className="mode-icon">{icon}</span>
                <span className="mode-label">{label}</span>
              </TabsTab>
            ))}
          </TabsList>
          {layout !== "phone" && (
            <>
              <span className="sp" />
              <ThemeButton />
              <button type="button" className="icon-btn" aria-label="Settings" title="Settings" onClick={() => openSettings()}>
                <SettingsIcon size={18} aria-hidden="true" />
              </button>
              <MondayMark className="mark" label="Monday" />
            </>
          )}
        </nav>

        <div className="stage" {...swipe}>
          {overview.recording && (
            <RecordingStrip overview={overview} recording={overview.recording} run={run} open={onLive ? undefined : openLive} />
          )}
          {desktop && overview.dictating && <DictationStrip live={overview.dictating} run={run} />}
          {banners}

          {/* Every mode stays on the page, so coming back finds it as it was, with undo intact. */}
          <TabsPanel value="meetings" className="mode" keepMounted {...left}
            data-left-panel={view.shown.some((panel) => panelPrefs.side[panel] === "left") || undefined}
            data-right={(rightPanels && panelPrefs.right) || undefined}
            style={{ "--right": `${rightWidth}px` } as CSSProperties}>
            <Library
              overview={overview}
              query={query}
              setQuery={search}
              searchRef={searchRef}
              tag={tag}
              setTag={setTag}
              toName={toName}
              clearToName={() => setToName(false)}
              results={results}
              resultsFor={found.query}
              open={open}
              openLive={openLive}
              prepare={closeMeeting}
              importFile={() => run(api.chooseImport())}
              run={run}
            />
            <MainBar title={meetingCrumb} areas={meetingAreas} back={back}>
              {upNext}
              {/* A phone has room for one: New meeting leads to Record. */}
              {(layout !== "phone" || preparing) && recordButton}
              {layout === "phone" && !preparing && (
                <button type="button" className="btn ghost sm" onClick={closeMeeting}>
                  <Plus size={16} aria-hidden="true" /> New meeting
                </button>
              )}
              {layout === "wide" && rightPanels && (
                <button type="button" className="icon-btn" data-toggles="right" aria-expanded={panelPrefs.right}
                  aria-label={panelPrefs.right ? "Hide right sidebar" : "Show right sidebar"}
                  title={panelPrefs.right ? "Hide right sidebar" : "Show right sidebar"}
                  onClick={() => setPanelPrefs((prefs) => ({ ...prefs, right: !prefs.right }))}>
                  <PanelRight size={18} aria-hidden="true" />
                </button>
              )}
            </MainBar>
            {detailShown ? (
              <MeetingPane
                key={shown}
                overview={overview}
                detail={detail}
                query={found.query}
                terms={found.found.terms}
                hits={hits}
                otherMatchCount={otherMatchCount}
                active={active}
                setActive={setActive}
                run={run}
                say={say}
                openSettings={openSettings}
                close={closeMeeting}
                panels={panels}
                personLink={(name) => {
                  const found = findPerson(people, name);
                  return found && { meetings: found.meetings, open: () => { setPerson(found.name); follow("people"); } };
                }}
              />
            ) : shown === null ? (
              <Prepare
                overview={overview}
                run={run}
                start={startRecording}
                openLive={openLive}
                importFile={() => run(api.chooseImport())}
                openRecordingSettings={() => openSettings("recording")}
                openDictation={desktop ? () => follow("dictation") : undefined}
                calendar={cal.configured && !isRecording && (
                  <HomeCalendarSection
                    events={cal.todayEvents}
                    todayIso={cal.todayIso}
                    canStart={canRecord}
                    onStartEvent={cal.startRecordingForEvent}
                    onJumpEvent={cal.jumpToEvent}
                    onOpenCalendar={cal.openToday}
                  />
                )}
              />
            ) : <main className="main-col" />}
          </TabsPanel>

          {desktop && (
            <TabsPanel value="dictation" className="mode" keepMounted {...left}>
              <DictationArea overview={overview} run={run} bar={(
                <MainBar title="Dictation" back={back}
                  areas={[{ pane: "list", label: "Recent dictations" }, { pane: "main", label: "Dictation" }]}>
                  {upNext}
                  {recordButton}
                </MainBar>
              )} />
            </TabsPanel>
          )}

          <TabsPanel value="people" className="mode" keepMounted {...left}>
            <PeopleArea
              people={people}
              chosen={person}
              choose={setPerson}
              openMeeting={(meeting, segment) => { setToName(false); openAt(meeting, segment); }}
              findSpeakersToName={() => {
                setQuery("");
                setTag(null);
                setToName(true);
                follow("meetings", "list");
                setPanelPrefs((prefs) => ({ ...prefs, left: true, front: "speakers" }));
                // A meeting with every speaker named would sit beside a list without it.
                if (shown !== null && !people?.unnamedMeetings.includes(shown)) run(api.select(null));
              }}
              record={overview.meetings.length === 0 && canRecord ? () => startRecording("") : undefined}
              revision={revision ?? 0}
              run={run}
              bar={(
                <MainBar title="People" back={back} areas={[{ pane: "list", label: "People" }, { pane: "main", label: "Person" }]}>
                  {upNext}
                  {recordButton}
                </MainBar>
              )}
            />
          </TabsPanel>

          <TabsPanel value="calendar" className="mode" keepMounted {...left}>
            <CalendarSidebar overview={overview} calendar={cal} connect={() => openSettings("calendar")} />
            <MainBar title="Calendar" back={back} areas={[{ pane: "list", label: "Month" }, { pane: "main", label: cal.configured ? "Schedule" : "Day" }]}>
              {recordButton}
            </MainBar>
            {cal.configured ? (
              <CalendarArea
                overview={overview}
                calendar={cal}
                onOpenMeeting={(id) => openAt(id)}
                onOpenLive={openLive}
                onOpenSettings={() => openSettings("calendar")}
              />
            ) : (
              <RecordedDay overview={overview} calendar={cal} openMeeting={(id) => openAt(id)} connect={() => openSettings("calendar")} />
            )}
          </TabsPanel>

          {covered && <div className="scrim" aria-hidden="true" onClick={() => setPane("main")} />}

          {importActions && <ImportStrip {...importActions} />}
        </div>
      </Tabs>

      <Confirm open={confirmCancelImport && importing} setOpen={setConfirmCancelImport}
        title="Cancel this import?" action="Cancel import" cancelLabel="Keep importing"
        disabled={!importing || importTask?.state.kind === "cancelling"}
        confirm={() => run(api.cancelImport())}>
        This removes the unfinished import. Your original audio file stays unchanged.
      </Confirm>

      <SettingsDialog
        open={settingsOpen}
        setOpen={setSettingsOpen}
        tab={settingsTab}
        setTab={setSettingsTab}
        overview={overview}
        appearance={appearance}
        updateAppearance={updateAppearance}
        reading={reading}
        updateReading={updateReading}
        openMeeting={() => {
          follow("meetings");
          closeMeeting();
        }}
        openModes={() => follow("dictation")}
        openWelcome={() => {
          setSettingsOpen(false);
          setWelcomeManual(true);
        }}
        onDirtyChange={setSettingsDirty}
        run={run}
      />

      <WelcomeSetup
        open={welcomeManual || overview.showWelcome}
        preview={!welcomeManual && overview.welcomePreview}
        overview={overview}
        appearance={!welcomeManual && overview.welcomePreview ? effectiveAppearance : appearance}
        updateAppearance={!welcomeManual && overview.welcomePreview ? updatePreviewAppearance : updateAppearance}
        onClose={() => {
          setPreviewAppearance(null);
          setWelcomeManual(false);
        }}
        run={run}
      />

      {dragging && (
        <div className="drop-overlay">
          <div>
            <strong>{importing ? "Another file is being imported" : "Drop to import as a meeting"}</strong>
            <span>
              {importing
                ? "Wait for it to finish, or cancel it, then drop this file again."
                : "WAV, MP3, M4A, FLAC, Ogg or Opus"}
            </span>
          </div>
        </div>
      )}
    </ShellContext>
  );
}

/** The newest overview. One that arrives late is ignored. */
function useOverview() {
  const [overview, setOverview] = useState<Overview>();
  useEffect(() => {
    const take = (next: Overview) => setOverview((now) => (now && now.seq > next.seq ? now : next));
    const { ready, stop } = on("overview", take);
    // Ask only once listening, so no change is missed in between.
    void ready.then(api.overview).then(take);
    return stop;
  }, []);
  return overview;
}

/** Every meeting, or the ones the search found, in the store's order: best first. */
function find(overview: Overview | undefined, { query, tag, found }: Search): Result[] {
  const meetings = overview?.meetings ?? [];
  if (!query && tag === null) return meetings.map((meeting) => ({ meeting, hits: noHits, notes: noNotes }));
  const byId = new Map(meetings.map((meeting) => [meeting.id, meeting]));
  return found.meetings.flatMap(({ meeting, hits, notes }) => {
    const item = byId.get(meeting);
    return item ? [{ meeting: item, hits, notes }] : [];
  });
}

/** A newer Monday: update, wait for the restart, or download it by hand (ARCHITECTURE D28). */
function UpdateBanner({ update, run }: { update: Update; run: (request: Promise<unknown>) => void }) {
  const { status } = update;
  const later = <button type="button" className="btn ghost" onClick={() => run(api.dismissUpdate())}>Later</button>;
  switch (status.kind) {
    case "available":
      return (
        <div className="banner">
          <span>Monday {status.version} is available.</span>
          <button type="button" className="btn" onClick={() => run(api.installUpdate())}>Update</button>
          {later}
        </div>
      );
    case "downloading":
      return (
        <div className="banner">
          <span>Downloading Monday {status.version}.</span>
          {status.percent !== null && (
            <progress value={status.percent} max={100} aria-label="Update download">{status.percent}%</progress>
          )}
        </div>
      );
    case "ready":
      return (
        <div className="banner">
          <span>
            Monday {status.version} is ready. Restart Monday to install it.
            {!update.canRestart && <small> You can restart when the recording or work under way is done.</small>}
          </span>
          <button type="button" className="btn" disabled={!update.canRestart} onClick={() => run(api.installUpdate())}>
            Restart now
          </button>
          {later}
        </div>
      );
    case "installing":
      return (
        <div className="banner">
          <span>Installing Monday {status.version}. Monday restarts when it is done.</span>
        </div>
      );
    case "installFailed":
      return (
        <div className="banner problem">
          <span>The update to Monday {status.version} failed. {status.error}</span>
          <button type="button" className="btn" onClick={() => run(api.installUpdate())}>Try again</button>
          <button type="button" className="btn ghost" onClick={() => run(api.openReleases())}>Download page</button>
          {later}
        </div>
      );
    default:
      return null;
  }
}

/** Shown while the speech model in use cannot run yet. */
function ModelBanner({ models, download }: { models: Models; download: (speech: SpeechModel) => void }) {
  if (models.ready) return null;
  const inUse = speechModel(models);
  const { download: running, failed } = models;
  if (running?.pack === models.inUse) {
    return (
      <div className="banner">
        <span>
          Downloading {inUse.name}: {fileSize(running.done)} of {fileSize(running.total)}.
          <small> This happens once. Transcription runs on this device.</small>
        </span>
        <progress value={running.done} max={running.total} aria-label="Model download">
          {percent(running.done / Math.max(1, running.total))}
        </progress>
      </div>
    );
  }
  return (
    <div className="banner">
      <span>
        {failed?.pack === models.inUse
          ? `The ${inUse.name} download failed: ${failed.error}`
          : running
            ? `Monday needs ${inUse.name} to transcribe. Another model is downloading first.`
            : `Monday needs ${inUse.name} to transcribe on this device.`}
      </span>
      <button type="button" className="btn" disabled={running !== null} onClick={() => download(models.inUse)}>
        Download {inUse.name}
      </button>
    </div>
  );
}
