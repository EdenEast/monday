import { AudioLines, FileUp, Settings as SettingsIcon, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, on } from "./api";
import type { Detail, Hit, Models, Overview } from "./bindings";
import { Library, type Result } from "./Library";
import { MeetingPane, type NotesLayout } from "./MeetingPane";
import { RecordBar } from "./RecordBar";
import { SettingsDialog } from "./SettingsDialog";
import { percent } from "./text";

const noHits: readonly Hit[] = [];

export function App() {
  const overview = useOverview();
  const [query, setQuery] = useState("");
  const [found, setFound] = useState({ query: "", hits: noHits });
  const [detail, setDetail] = useState<Detail>();
  const [active, setActive] = useState<number>();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [notesLayout, setNotesLayout] = useState<NotesLayout>({});
  const [dragging, setDragging] = useState(false);
  // At phone width the list and a meeting take turns on screen.
  const [browsing, setBrowsing] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean }>();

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
    const listeners = [on("drag", setDragging), on("open-settings", () => setSettingsOpen(true))];
    return () => listeners.forEach(({ stop }) => stop());
  }, []);

  const shown = overview?.shown ?? null;
  const revision = overview?.revision;
  useEffect(() => setBrowsing(false), [shown]);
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

  // A new search jumps to its first match in the meeting already open.
  // Opening another meeting sets its own line.
  const searched = useRef("");
  useEffect(() => {
    if (searched.current === found.query) return;
    searched.current = found.query;
    setActive(hits[0]?.segment);
  }, [found.query, hits]);

  if (!overview) return null;

  function open(meeting: number) {
    setActive(results.find((result) => result.meeting.id === meeting)?.hits[0]?.segment);
    setBrowsing(false);
    run(api.select(meeting));
  }

  function search(next: string) {
    setQuery(next);
    if (next.trim()) setBrowsing(true);
  }

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand"><span className="brand-icon"><AudioLines size={20} /></span>Monday</div>
        <span className="topbar-divider" />
        <span className="workspace-label">Meeting workspace</span>
        <span className="preview-label"><span />{overview.import?.status ?? "Local transcription"}</span>
        {overview.import
          ? <button className="secondary" onClick={() => run(api.cancelImport())}><X size={15} /> Cancel import</button>
          : !overview.settings.mobile && <button className="secondary" disabled={overview.models.kind !== "ready"} onClick={() => run(api.chooseImport())}><FileUp size={15} /> Import file</button>}
        <button className="secondary icon-button" aria-label="Settings" title="Settings" onClick={() => setSettingsOpen(true)}><SettingsIcon size={16} /></button>
      </header>

      <div className="banners" aria-live="polite">
        {overview.problems[0] !== undefined && <div className="banner problem">
          <span>{overview.problems[0]}{overview.problems.length > 1 && <small> and {overview.problems.length - 1} earlier</small>}</span>
          <button className="secondary" onClick={() => run(api.dismissProblems())}>Dismiss</button>
        </div>}
        {message !== undefined && <div className={message.error ? "banner problem" : "banner"}>
          <span>{message.text}</span>
          <button className="secondary" onClick={() => setMessage(undefined)}>Dismiss</button>
        </div>}
        <ModelBanner models={overview.models} download={() => run(api.downloadModels())} />
      </div>

      <div className="workspace" data-view={detail && !browsing ? "meeting" : "list"}>
        <Library overview={overview} query={query} setQuery={search} results={results} resultsFor={found.query}
          open={open} openLive={() => { setActive(undefined); setBrowsing(false); run(api.select(null)); }}
          browse={() => setBrowsing(true)} />
        {detail && detail.meeting.id === shown
          ? <MeetingPane key={shown} overview={overview} detail={detail} query={found.query} hits={hits}
              active={active} setActive={setActive} run={run} say={say} openSettings={() => setSettingsOpen(true)}
              notesLayout={notesLayout} setNotesLayout={setNotesLayout} />
          : <main className="meeting-pane">{shown === null && <div className="welcome">
              <h1>Ready to record</h1>
              <p>Start a recording to see the live transcript here{overview.settings.mobile ? "" : ", or import an audio file"}. Transcription runs on this device.</p>
            </div>}</main>}
      </div>

      <RecordBar overview={overview} run={run} started={() => setActive(undefined)} />
      <SettingsDialog open={settingsOpen} setOpen={setSettingsOpen} overview={overview} run={run} />
      {dragging && <div className="drop-overlay"><div>
        <strong>{overview.import ? "Another file is being imported" : "Drop to import as a meeting"}</strong>
        <span>{overview.import ? "Wait for it to finish, or cancel it, then drop this file again." : "WAV, MP3, M4A, FLAC, Ogg or Opus"}</span>
      </div></div>}
    </div>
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
    return <div className="banner">
      <span>Downloading the speech models: {megabytes(models.done)} of {megabytes(models.total)} MB.
        <small> This happens once. Transcription runs on this device.</small></span>
      <progress value={models.done} max={models.total} aria-label="Model download">{percent(models.done / models.total)}</progress>
    </div>;
  }
  return <div className="banner">
    <span>{models.failed !== null ? `The model download failed: ${models.failed}` : "Monday needs about 1.1 GB of models to transcribe on this device."}</span>
    <button className="secondary" onClick={download}>Download models</button>
  </div>;
}
