import { AudioLines, ChevronDown, Download, Mic, Settings as SettingsIcon, Volume2 } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, on } from "./api";
import { handleBack } from "./back";
import type { Detail, Hit, Models, Overview } from "./bindings";
import { Library, type Result } from "./Library";
import { MeetingPane, type NotesLayout } from "./MeetingPane";
import { applyReadingPrefs, loadReadingPrefs, saveReadingPrefs, type ReadingPrefs } from "./reading";
import { SettingsDialog, type SettingsTab } from "./SettingsDialog";
import { percent, shortKeys } from "./text";

const noHits: readonly Hit[] = [];

export function App() {
  const overview = useOverview();
  const [reading, setReading] = useState<ReadingPrefs>(loadReadingPrefs);
  const [query, setQuery] = useState("");
  const [found, setFound] = useState({ query: "", hits: noHits });
  const [detail, setDetail] = useState<Detail>();
  const [active, setActive] = useState<number>();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("notes");
  const [notesLayout, setNotesLayout] = useState<NotesLayout>({});
  const [dragging, setDragging] = useState(false);
  // At phone width the list and a meeting take turns on screen.
  const [browsing, setBrowsing] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean }>();
  const searchRef = useRef<HTMLInputElement>(null);
  // Counts the requests to focus search. The field may be hidden until the next render.
  const [searchFocus, setSearchFocus] = useState(0);

  const updateReading = useCallback((patch: Partial<ReadingPrefs>) => setReading((prev) => ({ ...prev, ...patch })), []);

  useEffect(() => {
    saveReadingPrefs(reading);
    applyReadingPrefs(reading);
    if (reading.theme !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const sync = () => applyReadingPrefs(reading);
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, [reading]);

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

  // Ctrl+K / Cmd+K focuses the meeting search field, unless a dialog is open.
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "k") return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      event.preventDefault();
      setBrowsing(true);
      setSearchFocus((count) => count + 1);
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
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
    if (!wanted) return setFound({ query: "", hits: noHits });
    let current = true;
    run(api.search(wanted).then((hits) => { if (current) setFound({ query: wanted, hits }); }));
    return () => { current = false; };
  }, [query, revision, run]);

  const results = useMemo(() => find(overview, found.query, found.hits), [overview, found]);
  const hits = results.find(({ meeting }) => meeting.id === shown)?.hits ?? noHits;
  const otherMatchCount = results.filter(({ meeting, hits: mHits }) => meeting.id !== shown && mHits.length > 0).length;

  // A new search jumps to its first match in the meeting already open.
  // Opening another meeting sets its own line.
  const searched = useRef("");
  useEffect(() => {
    if (searched.current === found.query) return;
    searched.current = found.query;
    setActive(hits[0]?.segment);
  }, [found.query, hits]);

  const isViewingLive = overview !== undefined && overview.recording !== null && shown === overview.recording.meeting;
  // `shown` is null only while the library is empty. Welcome then has its own
  // Start recording button, as the live meeting has its own panel.
  const mainHasControls = isViewingLive || shown === null;
  // At phone width the main column, with the banners, or the list is on screen.
  const view = !browsing && (detail !== undefined || shown === null) ? "main" : "list";
  const canReturnToList = view === "main" && shown !== null;

  // Keeps Android's back gesture (#52) reading live view state without re-binding.
  const canReturnRef = useRef(canReturnToList);
  canReturnRef.current = canReturnToList;
  useEffect(() => {
    window.__mondayBack = () => handleBack(canReturnRef.current, () => setBrowsing(true));
    return () => { delete window.__mondayBack; };
  }, []);

  if (!overview) return null;

  function open(meeting: number) {
    setBrowsing(false);
    // The meeting already open comes back where it was.
    if (meeting === shown) return;
    setActive(results.find((result) => result.meeting.id === meeting)?.hits[0]?.segment);
    run(api.select(meeting));
  }

  function search(next: string) {
    setQuery(next);
    if (next.trim()) setBrowsing(true);
  }

  return (
    <div className="app" data-view={view}>
      <Library
        overview={overview}
        query={query}
        setQuery={search}
        searchRef={searchRef}
        results={results}
        resultsFor={found.query}
        open={open}
        openLive={() => { setActive(undefined); setBrowsing(false); run(api.select(null)); }}
        openSettings={() => openSettings("notes")}
        importFile={() => run(api.chooseImport())}
        cancelImport={() => run(api.cancelImport())}
        run={run}
        started={() => setActive(undefined)}
        dockRedundant={mainHasControls}
      />

      <div className="main-col">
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
          <ModelBanner models={overview.models} download={() => run(api.downloadModels())} />
        </div>

        {detail && detail.meeting.id === shown ? (
          <MeetingPane
            key={shown}
            overview={overview}
            detail={detail}
            query={found.query}
            hits={hits}
            otherMatchCount={otherMatchCount}
            active={active}
            setActive={setActive}
            run={run}
            say={say}
            openSettings={openSettings}
            browse={() => setBrowsing(true)}
            notesLayout={notesLayout}
            setNotesLayout={setNotesLayout}
          />
        ) : (
          <main className="welcome-pane">
            {shown === null && (
              <WelcomeView
                overview={overview}
                startRecording={() => { setActive(undefined); run(api.startRecording()); }}
                importFile={() => run(api.chooseImport())}
                openRecordingSettings={() => openSettings("recording")}
                openSettings={() => openSettings("notes")}
              />
            )}
          </main>
        )}
      </div>

      <SettingsDialog
        open={settingsOpen}
        setOpen={setSettingsOpen}
        tab={settingsTab}
        setTab={setSettingsTab}
        overview={overview}
        reading={reading}
        updateReading={updateReading}
        run={run}
      />

      {dragging && (
        <div className="drop-overlay">
          <div>
            <strong>{overview.import ? "Another file is being imported" : "Drop to import as a meeting"}</strong>
            <span>
              {overview.import
                ? "Wait for it to finish, or cancel it, then drop this file again."
                : "WAV, MP3, M4A, FLAC, Ogg or Opus"}
            </span>
          </div>
        </div>
      )}
    </div>
  );
}

function WelcomeView({ overview, startRecording, importFile, openRecordingSettings, openSettings }: {
  overview: Overview;
  startRecording: () => void;
  importFile: () => void;
  openRecordingSettings: () => void;
  openSettings: () => void;
}) {
  const { models, settings } = overview;
  const ready = models.kind === "ready";
  return (
    <>
      <button type="button" className="icon-btn welcome-settings" aria-label="Settings" title="Settings" onClick={openSettings}>
        <SettingsIcon size={16} aria-hidden="true" />
      </button>
      <div className="welcome-in">
        <div className="orb" aria-hidden="true">
          <AudioLines size={44} strokeWidth={2} />
        </div>
        <h1>Ready when you are</h1>
        <p>
          Start recording and the transcript appears here as people talk. Everything is transcribed on this device.
        </p>
        <div className="welcome-acts">
          <button type="button" className="rec-btn" disabled={!ready} onClick={startRecording}>
            <span className="r" aria-hidden="true" />
            Start recording
            {settings.ownShortcuts && settings.record.error === null && (
              <span className="kbd">{shortKeys(settings.record.keys)}</span>
            )}
          </button>
          {!settings.mobile && (
            <button type="button" className="btn" disabled={!ready} onClick={importFile}>
              <Download size={16} aria-hidden="true" /> Import audio
            </button>
          )}
        </div>
        <div className="checks">
          <button type="button" className="check" onClick={openRecordingSettings} title="Choose microphone">
            <Mic size={14} aria-hidden="true" />
            <span>{settings.mic ?? "Default microphone"}</span>
            <ChevronDown size={13} aria-hidden="true" />
          </button>
          {!settings.mobile && (
            <button type="button" className="check" onClick={openRecordingSettings} title="Choose system audio output">
              <Volume2 size={14} aria-hidden="true" />
              <span>{settings.output ?? "System audio on"}</span>
              <ChevronDown size={13} aria-hidden="true" />
            </button>
          )}
          <span className="check borderless">
            <span className={ready ? "check-dot" : "check-dot warn"} aria-hidden="true" />
            {models.kind === "ready"
              ? "Speech models ready"
              : models.kind === "downloading"
                ? `Downloading models (${percent(models.done / Math.max(1, models.total))})`
                : "Speech models needed"}
          </span>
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

/** Every meeting, or the ones that match, best first: titles, then transcripts. */
function find(overview: Overview | undefined, query: string, hits: readonly Hit[]): Result[] {
  const meetings = overview?.meetings ?? [];
  if (!query) return meetings.map((meeting) => ({ meeting, hits: noHits }));
  const ranked = new Map<number, Hit[]>();
  for (const hit of hits) ranked.set(hit.meeting, [...(ranked.get(hit.meeting) ?? []), hit]);
  const named = meetings.filter(({ title }) => title.toLowerCase().includes(query.toLowerCase()));
  const said = [...ranked.keys()].flatMap((id) => meetings.filter((meeting) => meeting.id === id && !named.includes(meeting)));
  return [...named, ...said].map((meeting) => ({
    meeting,
    hits: (ranked.get(meeting.id) ?? []).sort((a, b) => a.at - b.at),
  }));
}

function ModelBanner({ models, download }: { models: Models; download: () => void }) {
  if (models.kind === "ready") return null;
  if (models.kind === "downloading") {
    const megabytes = (bytes: number) => Math.round(bytes / 1_000_000);
    return (
      <div className="banner">
        <span>
          Downloading the speech models: {megabytes(models.done)} of {megabytes(models.total)} MB.
          <small> This happens once. Transcription runs on this device.</small>
        </span>
        <progress value={models.done} max={models.total} aria-label="Model download">
          {percent(models.done / Math.max(1, models.total))}
        </progress>
      </div>
    );
  }
  return (
    <div className="banner">
      <span>
        {models.failed !== null
          ? `The model download failed: ${models.failed}`
          : "Monday needs about 1.1 GB of models to transcribe on this device."}
      </span>
      <button type="button" className="btn" onClick={download}>Download models</button>
    </div>
  );
}
