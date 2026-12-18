import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { ChevronLeft, Download, Keyboard, Mic, Monitor, PanelRight, Pause, Settings as SettingsIcon } from "lucide-react";
import appIcon from "../src-tauri/icons/icon.svg";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { api, on } from "./api";
import { handleBack } from "./back";
import type { Detail, Found, Hit, Models, Overview, People, SpeechModel } from "./bindings";
import { CalendarArea, HomeCalendarSection, UpNextButton } from "./Calendar";
import { useCalendar } from "./useCalendar";
import { DictationArea } from "./Dictation";
import { Confirm } from "./Confirm";
import { ImportStrip, isImportRunning } from "./Import";
import { Library, type Result } from "./Library";
import { MeetingPane, type NotesLayout } from "./MeetingPane";
import { findPerson, PeopleArea } from "./People";
import { applyReadingPrefs, loadReadingPrefs, saveReadingPrefs, type ReadingPrefs } from "./reading";
import { applyTheme, loadAppearancePrefs, resolveActiveTheme, saveAppearancePrefs, type AppearancePrefs } from "./theme";
import { LiveTimer, RecordingStrip } from "./Recording";
import { SettingsDialog, type SettingsTab } from "./SettingsDialog";
import { megabytes, percent, shortKeys, speechModel } from "./text";

const noHits: readonly Hit[] = [];
const noNotes: readonly string[] = [];
const nothingFound: Found = { terms: [], meetings: [] };

/** A search's results, with the text and tag they are for. */
type Search = { query: string; tag: string | null; found: Found };

/** The areas of the desktop app. Android has only meetings; Calendar is hidden when off. */
type Area = "meetings" | "calendar" | "people" | "dictation";

const areaKey = "monday.area";

/** The area used last. The first time, Meetings. */
function loadArea(): Area {
  try {
    const saved = localStorage.getItem(areaKey);
    return saved === "dictation" || saved === "people" || saved === "calendar" ? saved : "meetings";
  } catch {
    return "meetings";
  }
}

export function App() {
  const overview = useOverview();
  const [reading, setReading] = useState<ReadingPrefs>(loadReadingPrefs);
  const [appearance, setAppearance] = useState<AppearancePrefs>(loadAppearancePrefs);
  const [query, setQuery] = useState("");
  // The tag the list is kept to, like a folder.
  const [tag, setTag] = useState<string | null>(null);
  const [found, setFound] = useState<Search>({ query: "", tag: null, found: nothingFound });
  const [detail, setDetail] = useState<Detail>();
  const [active, setActive] = useState<number>();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("notes");
  const [area, setArea] = useState<Area>(loadArea);
  const [notesLayout, setNotesLayout] = useState<NotesLayout>({});
  // Everyone named when labelling speakers, and the person chosen in People.
  const [people, setPeople] = useState<People>();
  const [person, setPerson] = useState<string | null>(null);
  // The list is kept to meetings with speakers to name, and they open on Speakers.
  const [toName, setToName] = useState(false);
  const sideToggleRef = useRef<HTMLButtonElement>(null);
  const [dragging, setDragging] = useState(false);
  // At phone width the list and a meeting take turns on screen.
  const [browsing, setBrowsing] = useState(false);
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
      localStorage.setItem(areaKey, area);
    } catch {
      // Remembering the area is a convenience.
    }
  }, [area]);

  const updateReading = useCallback((patch: Partial<ReadingPrefs>) => setReading((prev) => ({ ...prev, ...patch })), []);

  useEffect(() => {
    saveReadingPrefs(reading);
    applyReadingPrefs(reading);
  }, [reading]);

  useEffect(() => {
    saveAppearancePrefs(appearance);
    applyTheme(resolveActiveTheme(appearance));
    if (appearance.mode !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = () => applyTheme(resolveActiveTheme(appearance));
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, [appearance]);

  // The tray can ask for Settings while they are open. They then stay on the
  // page the person is on, so an unsaved template is not lost.
  const settingsShown = useRef(false);
  useEffect(() => { settingsShown.current = settingsOpen; }, [settingsOpen]);
  const openSettings = useCallback((tab: SettingsTab = "notes") => {
    if (settingsShown.current) return;
    setSettingsTab(tab);
    setSettingsOpen(true);
  }, []);

  const run = useCallback((request: Promise<unknown>) => {
    request.catch((error: unknown) => setMessage({ text: error instanceof Error ? error.message : String(error), error: true }));
  }, []);
  const say = useCallback((text: string) => setMessage({ text, error: false }), []);

  const openImportedMeeting = useCallback((meeting: number) => {
    setArea("meetings");
    setBrowsing(false);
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
    const listeners = [on("drag", setDragging), on("open-settings", () => openSettings("notes"))];
    return () => listeners.forEach(({ stop }) => stop());
  }, [openSettings]);

  // Ctrl+K / Cmd+K focuses meeting search; Ctrl+, / Cmd+, opens Settings, unless a dialog is open.
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      if (event.key.toLowerCase() === "k") {
        event.preventDefault();
        setArea("meetings");
        setBrowsing(true);
        setSearchFocus((count) => count + 1);
      } else if (event.key === ",") {
        event.preventDefault();
        openSettings("notes");
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [openSettings]);
  // After the render that shows the list at phone width, so the field can take focus.
  useLayoutEffect(() => {
    if (searchFocus === 0) return;
    searchRef.current?.focus();
    searchRef.current?.select();
  }, [searchFocus]);

  const shown = overview?.shown ?? null;
  const revision = overview?.revision;
  useEffect(() => setBrowsing(false), [shown]);
  // A stopped recording opens in place of the list, however it was stopped:
  // the list, a shortcut or the tray. `shown` may not change, so it is watched itself.
  const recordingMeeting = overview?.recording?.meeting ?? null;
  const wasRecording = useRef(recordingMeeting);
  useEffect(() => {
    if (wasRecording.current !== null && recordingMeeting === null) setBrowsing(false);
    wasRecording.current = recordingMeeting;
  }, [recordingMeeting]);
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

  // Only the desktop app has People.
  const mobile = overview?.settings.mobile ?? true;
  useEffect(() => {
    if (mobile) return;
    let current = true;
    run(api.people().then((loaded) => { if (current) setPeople(loaded); }));
    return () => { current = false; };
  }, [mobile, revision, run]);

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
  const noteMatches = shownResult?.notes.length ?? 0;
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
  // Welcome has its own Start recording button, as the live meeting has its own panel.
  const mainHasControls = isViewingLive || shown === null;
  // At phone width the main column, with the banners, or the list is on screen.
  const view = !browsing && (detail !== undefined || shown === null) ? "main" : "list";
  const canReturnToList = view === "main" && (shown !== null || (overview?.meetings.length ?? 0) > 0);

  // Keeps Android's back gesture (#52) reading live view state without re-binding.
  const canReturnRef = useRef(canReturnToList);
  canReturnRef.current = canReturnToList;
  useEffect(() => {
    window.__mondayBack = () => handleBack(canReturnRef.current, () => setBrowsing(true));
    return () => { delete window.__mondayBack; };
  }, []);

  // Only the desktop app dictates, so only it has areas.
  const desktop = !overview?.settings.mobile;
  const cal = useCalendar({
    overview,
    desktop,
    active: desktop && area === "calendar",
    onShowCalendar: () => setArea("calendar"),
    onShowMeetings: () => {
      setActive(undefined);
      setBrowsing(false);
      setArea("meetings");
    },
    onStartRecording: (title, eventId) => {
      run(api.startRecordingForEvent(title, eventId));
    },
  });

  // If the calendar is turned off while on the Calendar tab, return to Meetings.
  useEffect(() => {
    if (overview && area === "calendar" && !cal.configured) {
      setArea("meetings");
    }
  }, [area, cal.configured, overview]);

  if (!overview) return null;
  const hasCalendarTab = desktop && cal.configured;
  const showing: Area = !desktop ? "meetings" : (area === "calendar" && !hasCalendarTab ? "meetings" : area);

  function open(meeting: number) {
    setBrowsing(false);
    // The meeting already open comes back where it was.
    if (meeting === shown) return;
    setActive(results.find((result) => result.meeting.id === meeting)?.hits[0]?.segment);
    run(api.select(meeting));
  }

  /** Opens a meeting from People, at one of its lines if given. */
  function openAt(meeting: number, segment?: number) {
    setArea("meetings");
    setBrowsing(false);
    setActive(segment);
    if (meeting !== shown) run(api.select(meeting));
  }

  function openPerson(name: string) {
    setPerson(name);
    setArea("people");
  }

  function search(next: string) {
    setQuery(next);
    if (next.trim()) setBrowsing(true);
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
    </div>
  );

  const openLive = () => {
    if (!overview.recording) return;
    setActive(undefined);
    setBrowsing(false);
    run(api.select(overview.recording.meeting));
  };
  const closeMeeting = () => {
    setActive(undefined);
    setBrowsing(false);
    run(api.select(null));
  };
  const importActions = overview.import ? {
    task: overview.import,
    cancel: () => setConfirmCancelImport(true),
    retry: () => run(api.retryImport()),
    choose: () => run(api.chooseImport()),
    dismiss: () => run(api.dismissImport()),
    openMeeting: openImportedMeeting,
  } : null;

  const isRecording = overview.recording !== null;
  const isPaused = overview.recording?.paused === true;
  const isHome = showing === "meetings" && shown === null && !isRecording;
  const shellClass = isRecording ? (isPaused ? "shell paused" : "shell recording") : "shell";
  const hasMeetingSide = showing === "meetings" && detail !== undefined && detail.meeting.id === shown && !isViewingLive;
  const hasCalendarSide = showing === "calendar" && cal.configured;
  const hasSidePanel = hasMeetingSide || hasCalendarSide;
  const sideOpen = hasMeetingSide ? (notesLayout.open ?? true) : (hasCalendarSide ? cal.sideOpen : false);
  const toggleSide = () => {
    if (showing === "calendar") cal.setSideOpen((v) => !v);
    else setNotesLayout((layout) => ({ ...layout, open: !(layout.open ?? true) }));
  };

  const meetings = showing === "meetings" && (
    <>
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
        openSettings={() => openSettings("notes")}
        importFile={() => run(api.chooseImport())}
        run={run}
        started={() => setActive(undefined)}
        dockRedundant={mainHasControls}
        topBar={desktop}
      />

      <div className="main-col">
        {banners}

        {detail && detail.meeting.id === shown ? (
          <MeetingPane
            key={shown}
            overview={overview}
            detail={detail}
            query={found.query}
            terms={found.found.terms}
            hits={hits}
            noteMatches={noteMatches}
            otherMatchCount={otherMatchCount}
            active={active}
            setActive={setActive}
            run={run}
            say={say}
            openSettings={openSettings}
            browse={() => setBrowsing(true)}
            close={closeMeeting}
            notesLayout={notesLayout}
            setNotesLayout={setNotesLayout}
            sideToggleRef={sideToggleRef}
            startOnSpeakers={toName}
            personLink={desktop ? (name) => {
              const found = findPerson(people, name);
              return found && { meetings: found.meetings, open: () => openPerson(found.name) };
            } : undefined}
          />
        ) : (
          <main className="welcome-pane">
            {shown === null && (
              <WelcomeView
                overview={overview}
                startRecording={() => { setActive(undefined); run(api.startRecording()); }}
                openLive={openLive}
                importFile={() => run(api.chooseImport())}
                browse={overview.meetings.length > 0 ? () => setBrowsing(true) : undefined}
                openRecordingSettings={() => openSettings("recording")}
                openSettings={() => openSettings("notes")}
                openDictation={desktop ? () => setArea("dictation") : undefined}
                calendar={hasCalendarTab && !isRecording ? (
                  <HomeCalendarSection
                    events={cal.todayEvents}
                    todayIso={cal.todayIso}
                    canStart={overview.models.ready && !overview.starting}
                    onStartEvent={cal.startRecordingForEvent}
                    onJumpEvent={cal.jumpToEvent}
                    onOpenCalendar={cal.openToday}
                  />
                ) : undefined}
              />
            )}
          </main>
        )}
      </div>
    </>
  );

  const content = (
    <>
      {desktop && (
        <TopBar
          area={showing}
          overview={overview}
          showCalendarTab={hasCalendarTab}
          upNext={hasCalendarTab && showing !== "calendar" && !isHome ? (
            <UpNextButton
              events={cal.todayEvents}
              todayIso={cal.todayIso}
              sourceLabel={overview.settings.calendar.sourceLabel ?? "Calendar"}
              isRecording={isRecording}
              onLive={showing === "meetings" && isViewingLive}
              canStart={overview.models.ready && !overview.starting}
              onStartEvent={cal.startRecordingForEvent}
              onJumpEvent={cal.jumpToEvent}
              onOpenCalendar={cal.openToday}
              onOpenLive={() => { setArea("meetings"); openLive(); }}
            />
          ) : undefined}
          hideRecord={isHome}
          hasSidePanel={hasSidePanel}
          sideOpen={sideOpen}
          sideControlsId={showing === "calendar" ? "calendar-side-panel" : "meeting-side-panel"}
          toggleSide={toggleSide}
          sideToggleRef={sideToggleRef}
          startRecording={() => { setArea("meetings"); setActive(undefined); run(api.startRecording()); }}
          openLive={() => { setArea("meetings"); openLive(); }}
          openSettings={() => openSettings("notes")}
        />
      )}
      {showing !== "meetings" && overview.recording && (
        <RecordingStrip overview={overview} recording={overview.recording} run={run}
          open={() => { setArea("meetings"); openLive(); }} />
      )}

      {desktop && hasCalendarTab && (
        <TabsPanel value="calendar" className="calendar-col" keepMounted>
          {showing === "calendar" && (
            <>
              {banners}
              <CalendarArea
                overview={overview}
                calendar={cal}
                onOpenMeeting={(id) => { setArea("meetings"); open(id); }}
                onOpenLive={() => { setArea("meetings"); openLive(); }}
                onOpenSettings={() => openSettings("calendar")}
              />
            </>
          )}
        </TabsPanel>
      )}
      {desktop && (
        <TabsPanel value="dictation" className="dictation-col" keepMounted>
          {showing === "dictation" && (
            <>
              {banners}
              <DictationArea overview={overview} run={run} openSettings={openSettings} />
            </>
          )}
        </TabsPanel>
      )}
      {desktop && (
        <TabsPanel value="people" className="people-col" keepMounted>
          {showing === "people" && banners}
          {/* Stays mounted, so coming back from a meeting finds the same person, search and open rows. */}
          <PeopleArea
            people={people}
            chosen={person}
            choose={setPerson}
            openMeeting={(meeting, segment) => { setToName(false); openAt(meeting, segment); }}
            findSpeakersToName={() => {
              setQuery("");
              setTag(null);
              setToName(true);
              setArea("meetings");
              setBrowsing(true);
              // A meeting with every speaker named would sit beside a list without it.
              if (shown !== null && !people?.unnamedMeetings.includes(shown)) closeMeeting();
            }}
            record={overview.meetings.length === 0 ? () => { setArea("meetings"); run(api.startRecording()); } : undefined}
            revision={revision ?? 0}
            run={run}
          />
        </TabsPanel>
      )}
      {desktop ? (
        <TabsPanel value="meetings" className="app" data-view={view} keepMounted>{meetings}</TabsPanel>
      ) : (
        <div className="app" data-view={view}>{meetings}</div>
      )}

      {importActions && (
        <ImportStrip {...importActions} />
      )}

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
        updateAppearance={setAppearance}
        reading={reading}
        updateReading={updateReading}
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
    </>
  );
  return desktop ? (
    <Tabs className={shellClass} value={showing} onValueChange={(value) => { if (value) setArea(value); }}>
      {content}
    </Tabs>
  ) : <div className={shellClass}>{content}</div>;
}

/** The desktop app's top bar: Meetings, Calendar, People and Dictation, recording status or idle Record, side panel toggle, and Settings. */
function TopBar({ area, overview, showCalendarTab, upNext, hideRecord, hasSidePanel, sideOpen, sideControlsId, toggleSide, sideToggleRef, startRecording, openLive, openSettings }: {
  area: Area;
  overview: Overview;
  showCalendarTab: boolean;
  upNext?: ReactNode;
  hideRecord: boolean;
  hasSidePanel: boolean;
  sideOpen: boolean;
  sideControlsId: string;
  toggleSide: () => void;
  sideToggleRef: RefObject<HTMLButtonElement | null>;
  startRecording: () => void;
  openLive: () => void;
  openSettings: () => void;
}) {
  const { recording, settings, models, starting } = overview;
  const tab = (id: Area, label: string, extra?: ReactNode) => (
    <TabsTab className="tab" value={id}>{label}{extra}</TabsTab>
  );
  const shortcut = settings.shortcuts !== "external" && settings.record.keys !== "" && settings.record.error === null
    ? shortKeys(settings.record.keys)
    : null;
  return (
    <header className="topbar">
      <span className="top-brand">
        <img className="mark" src={appIcon} alt="" />
        Monday
      </span>
      <TabsList className="tabs" aria-label="Areas">
        {tab("meetings", "Meetings", recording && area !== "meetings" && <span className="tab-dot" title="A meeting is recording" />)}
        {showCalendarTab && tab("calendar", "Calendar")}
        {tab("people", "People")}
        {tab("dictation", "Dictation")}
      </TabsList>
      <span className="sp" />
      {upNext}
      {recording ? (
        <button type="button" className={recording.paused ? "status-badge paused" : "status-badge"}
          onClick={openLive} title="Open the active recording">
          {recording.paused
            ? <><Pause size={12} strokeWidth={2.5} aria-hidden="true" /> Paused · <LiveTimer recording={recording} /></>
            : <><span className="dot" aria-hidden="true" /> Recording · <LiveTimer recording={recording} /></>}
        </button>
      ) : !hideRecord && (
        <button type="button" className="btn idle" disabled={!models.ready || starting} onClick={startRecording}>
          <span className="rdot" aria-hidden="true" />
          Record
          {shortcut && <kbd>{shortcut}</kbd>}
        </button>
      )}
      {hasSidePanel && (
        <button
          ref={sideToggleRef}
          type="button"
          className={sideOpen ? "icon-btn panel-toggle on" : "icon-btn panel-toggle"}
          aria-label={sideOpen ? "Hide right panel" : "Show right panel"}
          aria-controls={sideControlsId}
          aria-expanded={sideOpen}
          title={sideOpen ? "Hide right panel" : "Show right panel"}
          onClick={toggleSide}
        >
          <PanelRight size={17} aria-hidden="true" />
        </button>
      )}
      <button type="button" className="icon-btn" aria-label="Settings" title="Settings" onClick={openSettings}>
        <SettingsIcon size={17} aria-hidden="true" />
      </button>
    </header>
  );
}

function WelcomeView({ overview, startRecording, openLive, importFile, browse, openRecordingSettings, openSettings, openDictation, calendar }: {
  overview: Overview;
  startRecording: () => void;
  openLive: () => void;
  importFile: () => void;
  /** Returns to the meeting list at phone width when meetings exist. */
  browse: (() => void) | undefined;
  openRecordingSettings: () => void;
  openSettings: () => void;
  /** Opens the Dictation area. Only the desktop app has one. */
  openDictation: (() => void) | undefined;
  calendar?: ReactNode;
}) {
  const { models, settings, recording } = overview;
  const { ready } = models;
  const inUse = speechModel(models);
  const downloading = models.download?.pack === models.inUse ? models.download : null;
  const recordKeys = settings.shortcuts !== "external" && settings.record.keys !== "" && settings.record.error === null
    ? shortKeys(settings.record.keys)
    : null;
  const dictateKeys = settings.shortcuts !== "external" && settings.dictate.keys !== "" && settings.dictate.error === null
    ? shortKeys(settings.dictate.keys)
    : null;
  return (
    <>
      {browse && (
        <button type="button" className="ptop-back welcome-back" aria-label="All meetings" onClick={browse}>
          <ChevronLeft size={16} aria-hidden="true" /> Meetings
        </button>
      )}
      <button type="button" className="icon-btn welcome-settings" aria-label="Settings" title="Settings" onClick={openSettings}>
        <SettingsIcon size={16} aria-hidden="true" />
      </button>
      <div className={calendar ? "welcome-in has-calendar" : "welcome-in"}>
        <h1>{recording ? "Recording in progress" : "Ready to record"}</h1>
        <div className="welcome-acts">
          {recording ? (
            <button type="button" className="bigrec" onClick={openLive}>
              <span className="r" aria-hidden="true" />
              Open recording
            </button>
          ) : (
            <button type="button" className="bigrec" disabled={!ready || overview.starting} onClick={startRecording}>
              <span className="r" aria-hidden="true" />
              Start recording
            </button>
          )}
          {!settings.mobile && (
            <button type="button" className="btn" disabled={!ready || isImportRunning(overview.import)} onClick={importFile}>
              <Download size={16} aria-hidden="true" /> Import audio
            </button>
          )}
        </div>
        {recordKeys && <p><kbd>{recordKeys}</kbd> from anywhere</p>}
        {calendar}
        <div className="checks">
          <button type="button" className="check" onClick={openRecordingSettings} title="Choose microphone">
            <Mic size={16} aria-hidden="true" />
            <div>
              <strong>Microphone</strong>
              <span className="d">{settings.mic ?? "Default microphone"}</span>
            </div>
            <span className={ready ? "ok" : "ok warn"}>
              {ready
                ? "✓ Ready"
                : downloading
                  ? `${percent(downloading.done / Math.max(1, downloading.total))}`
                  : `${inUse.name} needed`}
            </span>
          </button>
          {!settings.mobile && (
            <button type="button" className="check" onClick={openRecordingSettings} title="Choose computer audio">
              <Monitor size={16} aria-hidden="true" />
              <div>
                <strong>Computer audio</strong>
                <span className="d">{settings.output ?? "Default output"}</span>
              </div>
              <span className="ok">✓ Ready</span>
            </button>
          )}
          {openDictation && (
            <button type="button" className="check" onClick={openDictation}>
              <Keyboard size={16} aria-hidden="true" />
              <div>
                <strong>Dictate into any app</strong>
                <span className="d">
                  {dictateKeys ? <>Hold <kbd>{dictateKeys}</kbd> and talk</> : "Set a shortcut in Settings"}
                </span>
              </div>
              <span className="ok">✓ On</span>
            </button>
          )}
        </div>
      </div>
    </>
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

/** Shown while the speech model in use cannot run yet. */
function ModelBanner({ models, download }: { models: Models; download: (speech: SpeechModel) => void }) {
  if (models.ready) return null;
  const inUse = speechModel(models);
  const { download: running, failed } = models;
  if (running?.pack === models.inUse) {
    return (
      <div className="banner">
        <span>
          Downloading {inUse.name}: {megabytes(running.done)} of {megabytes(running.total)} MB.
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
