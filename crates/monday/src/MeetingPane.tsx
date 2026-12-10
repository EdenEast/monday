import { ChevronDown, ChevronUp, Search } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { api } from "./api";
import type { Detail, Hit, Overview, Term } from "./bindings";
import { MeetingHeader, type MeetingTab } from "./MeetingHeader";
import { dividerWidth, NotesDock, NotesTabPanel } from "./NotesDock";
import { PlayerBar, usePlayhead } from "./PlayerBar";
import { LivePanel } from "./Recording";
import type { SettingsTab } from "./SettingsDialog";
import { SpeakersPanel } from "./SpeakersPanel";
import { voiceKey } from "./text";
import { PauseMark, TranscriptLine, type CiteKind, type Heard, type Line } from "./TranscriptLine";

export type NotesLayout = { open?: boolean; width?: number };

const minNotesWidth = 280;
const minSplitWidth = 640;

type Props = {
  overview: Overview;
  detail: Detail;
  query: string;
  /** What the search looks for, marked in the transcript and notes. */
  terms: readonly Term[];
  /** This meeting's matching lines, in time order. */
  hits: readonly Hit[];
  /** How many of this meeting's notes match. */
  noteMatches: number;
  otherMatchCount: number;
  active: number | undefined;
  setActive: (segment: number | undefined) => void;
  /** Runs a request, and shows why it failed. */
  run: (request: Promise<unknown>) => void;
  say: (message: string) => void;
  openSettings: (tab?: SettingsTab) => void;
  browse: () => void;
  notesLayout: NotesLayout;
  setNotesLayout: Dispatch<SetStateAction<NotesLayout>>;
};

export function MeetingPane({
  overview, detail, query, terms, hits, noteMatches, otherMatchCount, active, setActive,
  run, say, openSettings, browse, notesLayout, setNotesLayout,
}: Props) {
  const { meeting, speakers, rows } = detail;
  const isLive = overview.recording?.meeting === meeting.id;
  const lines = useMemo(() => rows.filter((row): row is Line => row.kind === "line"), [rows]);
  const voices = useMemo(() => [...new Map(lines.map((line) => [voiceKey(line.voice), line])).values()], [lines]);
  const lineById = useMemo(() => new Map(lines.map((line) => [line.id, line])), [lines]);

  const [tab, setTab] = useState<MeetingTab>("transcript");
  const showSpeakers = tab === "speakers" && !isLive && speakers.length > 0;
  const [moving, setMoving] = useState<number>();
  const hasSearchHits = query.trim().length > 0 && hits.length > 0;
  const notesOnly = query.trim().length > 0 && hits.length === 0 && noteMatches > 0;
  // A search shows its lines in the transcript, or the notes if only they match.
  useEffect(() => { if (query) setTab(notesOnly ? "notes" : "transcript"); }, [query, notesOnly]);

  const writingNotes = overview.writingNotes.includes(meeting.id);
  const notesError = overview.notesFailure?.meeting === meeting.id ? overview.notesFailure.error : undefined;

  // The lines that decisions and action items cite, tagged with the first that cites them.
  const lineCitations = useMemo(() => {
    const map = new Map<number, CiteKind>();
    for (const { kind, items } of detail.notes?.sections ?? []) {
      if (kind === "summary") continue;
      for (const { sources } of items) {
        for (const source of sources) if (!map.has(source)) map.set(source, kind);
      }
    }
    return map;
  }, [detail.notes]);

  // Every cited time, pinned on the player's timeline when not searching.
  const citedTimes = useMemo(() => (detail.notes?.sections ?? []).flatMap(({ items }) =>
    items.flatMap(({ sources }) => sources.flatMap((source) => lineById.get(source)?.at ?? []))), [detail.notes, lineById]);

  const playerActivity = useMemo(
    () => lines.map((line) => ({ at: line.at, weight: Math.max(1, line.text.length / 40) })),
    [lines],
  );

  // The notes dock runs the full height beside the header and transcript, so it shares the pane's width.
  const content = useRef<HTMLElement>(null);
  const [contentWidth, setContentWidth] = useState(0);
  useLayoutEffect(() => {
    const element = content.current;
    if (!element) return;
    const measure = () => setContentWidth(Math.floor(element.getBoundingClientRect().width));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const canWriteNotes = !isLive && meeting.state.kind === "ready" && lines.length > 0;
  const hasNotesPanel = !isLive && (canWriteNotes || detail.notes !== null || writingNotes || notesError !== undefined || hasSearchHits || notesOnly);
  const measured = contentWidth > 0;
  const compactNotes = measured && contentWidth < minSplitWidth;
  // On narrow screens notes move into the tab bar instead of a side dock.
  const showNotesTab = compactNotes && hasNotesPanel;
  const dockedNotes = measured && !compactNotes && hasNotesPanel;
  const notesOpen = dockedNotes && (notesLayout.open ?? true);
  const notesMax = Math.max(0, contentWidth - dividerWidth);
  const notesMin = Math.min(minNotesWidth, notesMax);
  const clampNotesWidth = (width: number) => Math.min(notesMax, Math.max(notesMin, width));
  const notesWidth = clampNotesWidth(notesLayout.width ?? 380);
  const transcriptCovered = notesOpen && notesWidth === notesMax;

  const viewingNotesTab = showNotesTab && tab === "notes";
  const behindTranscript = showSpeakers || viewingNotesTab;
  useEffect(() => {
    if (!showNotesTab && tab === "notes") setTab("transcript");
  }, [showNotesTab, tab]);

  // Closing the notes gives focus to the button that shows them, once it is back on screen.
  const notesToggle = useRef<HTMLButtonElement>(null);
  const refocusToggle = useRef(false);
  function closeNotes() {
    refocusToggle.current = true;
    setNotesLayout((layout) => ({ ...layout, open: false }));
  }
  useLayoutEffect(() => {
    if (notesOpen || !refocusToggle.current) return;
    refocusToggle.current = false;
    notesToggle.current?.focus();
  }, [notesOpen]);

  const pane = useRef<HTMLElement>(null);
  const focusSource = useRef(false);
  const following = useRef(true);
  const ownScroll = useRef(false);

  // The transcript stays laid out behind the Speakers and Notes tabs, so scroll and jumps hold.
  useLayoutEffect(() => {
    const element = pane.current;
    if (!element) return;
    const row = active === undefined ? null : element.querySelector<HTMLElement>(`[data-segment="${active}"]`);
    if (!row || transcriptCovered || behindTranscript) return;
    ownScroll.current = true;
    row.scrollIntoView({ block: "center" });
    if (focusSource.current) {
      focusSource.current = false;
      row.focus({ preventScroll: true });
    }
  }, [active, transcriptCovered, behindTranscript]);

  useLayoutEffect(() => {
    const element = pane.current;
    if (element && isLive && following.current) element.scrollTop = element.scrollHeight;
  }, [rows, isLive]);

  const playhead = overview.playhead?.meeting === meeting.id ? overview.playhead : null;
  const lineAt = useCallback((at: number) => lines.findLast((line) => line.at <= at)?.id, [lines]);
  const playedLine = usePlayhead(playhead, lineAt);
  const currentId = playhead?.example?.clip.segment ?? playedLine;
  const current = currentId === undefined ? undefined : lineById.get(currentId);
  const reading = useRef(true);
  const [away, setAway] = useState(false);

  function currentInView() {
    const row = pane.current?.querySelector(".line[data-current]")?.getBoundingClientRect();
    const view = pane.current?.getBoundingClientRect();
    if (!row || !view) return true;
    return row.bottom > view.top && row.top < view.bottom;
  }

  function showCurrent() {
    reading.current = true;
    ownScroll.current = false;
    setAway(false);
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    pane.current?.querySelector(".line[data-current]")?.scrollIntoView({ block: "center", behavior: still ? "auto" : "smooth" });
  }

  useLayoutEffect(() => {
    if (currentId === undefined || transcriptCovered || behindTranscript || playhead?.example) return;
    if (reading.current || currentInView()) showCurrent();
    else setAway(true);
  }, [currentId, transcriptCovered, behindTranscript, playhead?.example]);

  function jumpTo(segment: number) {
    setTab("transcript");
    ownScroll.current = true;
    setActive(segment);
    pane.current?.querySelector(`[data-segment="${segment}"]`)?.scrollIntoView({ block: "nearest" });
  }

  function openSource(segment: number) {
    if (transcriptCovered || behindTranscript) {
      focusSource.current = true;
      if (transcriptCovered) setNotesLayout((layout) => ({ ...layout, open: false }));
      setTab("transcript");
      setActive(segment);
    } else {
      jumpTo(segment);
    }
  }

  function openExampleSource(segment: number) {
    // Keep the example paused while reading context, and do not follow its
    // playback position over the line the user explicitly asked to read.
    if (playhead?.example && playhead.playing) run(api.pausePlayback());
    reading.current = false;
    openSource(segment);
  }

  const seek = useCallback((at: number, playing: boolean) => {
    reading.current = true;
    return api.seek(meeting.id, at, playing);
  }, [meeting.id]);

  const exampleSegment = playhead?.example?.clip.segment;
  const seekPlayer = useCallback((at: number, playing: boolean) =>
    exampleSegment === undefined ? seek(at, playing) : api.playExample(meeting.id, exampleSegment, at, playing),
  [exampleSegment, meeting.id, seek]);

  const play = useCallback((line: Line, heard: Heard) => {
    reading.current = true;
    run(heard === "playing" ? api.pausePlayback() : heard === "paused" ? api.resumePlayback() : seek(line.at, true));
  }, [seek, run]);

  function closePlayer() {
    run(api.stopPlayback());
    if (active === currentId) setActive(undefined);
    pane.current?.focus({ preventScroll: true });
  }

  const startMoving = useCallback((segment: number) => setMoving((now) => (now === segment ? undefined : segment)), []);
  /** Which match the active line is, or -1 when it is not one. */
  const found = hits.findIndex(({ segment }) => segment === active);
  const hitTimes = useMemo(() => hits.map((hit) => hit.at), [hits]);

  function step(by: number) {
    const next = found < 0 ? hits.at(by > 0 ? 0 : -1) : hits[(found + by + hits.length) % hits.length];
    if (next) jumpTo(next.segment);
  }

  const lastLineId = lines.at(-1)?.id;
  const notesProps = {
    overview,
    detail,
    lineById,
    query,
    terms,
    hits,
    hasSearchHits,
    noteMatches,
    otherMatchCount,
    active,
    currentId,
    playing: playhead?.playing ?? false,
    canWriteNotes,
    writing: writingNotes,
    error: notesError,
    openSource,
    openSettings,
    run,
  };

  return (
    <main ref={content} className="meeting-pane">
      <div className="meeting-main" inert={transcriptCovered}>
        <MeetingHeader
          overview={overview}
          detail={detail}
          lines={lines}
          voices={voices}
          isLive={isLive}
          tab={tab}
          setTab={setTab}
          showNotesTab={showNotesTab}
          noteMatches={noteMatches}
          canShowNotes={dockedNotes && !notesOpen}
          notesToggle={notesToggle}
          openNotes={() => setNotesLayout((layout) => ({ ...layout, open: true }))}
          browse={browse}
          run={run}
          say={say}
        />

        <div className={isLive ? "meeting-content live-split" : "meeting-content"}>
          <div className="transcript-pane">
            <div className="transcript-stack">
              {/* Kept laid out behind the Speakers and Notes tabs, so its scroll and jumps hold. */}
              <div className="transcript-view" inert={behindTranscript} data-behind={behindTranscript || undefined}>
                {hasSearchHits && (
                  <div className="findbar" role="group" aria-label="Matching lines">
                    <Search size={15} aria-hidden="true" />
                    <span>
                      {found < 0
                        ? <>“{query}” · {hits.length} {hits.length === 1 ? "match" : "matches"} in the transcript</>
                        : <>“{query}” · match <b>{found + 1}</b> of {hits.length} in the transcript</>}
                    </span>
                    <span className="sp" />
                    <button type="button" className="btn" aria-label="Previous match" title="Previous match" onClick={() => step(-1)}>
                      <ChevronUp size={15} aria-hidden="true" />
                    </button>
                    <button type="button" className="btn" aria-label="Next match" title="Next match" onClick={() => step(1)}>
                      <ChevronDown size={15} aria-hidden="true" />
                    </button>
                  </div>
                )}

                {!isLive && detail.staleLines > 0 && (
                  <div className="findbar wordsbar" role="status">
                    <span>
                      Your words changed since this meeting was transcribed.{" "}
                      <b>{detail.staleLines} {detail.staleLines === 1 ? "line" : "lines"}</b> would be written differently.
                    </span>
                    <span className="sp" />
                    <button type="button" className="btn" onClick={() => openSettings("words")}>Edit words</button>
                    <button type="button" className="btn primary" onClick={() => run(api.refixMeeting(meeting.id))}>
                      Update transcript
                    </button>
                  </div>
                )}

                <div className="tx-scroll-fade">
                  <section ref={pane} className="transcript" aria-label="Transcript" tabIndex={0}
                    onWheel={() => { ownScroll.current = true; }}
                    onTouchMove={() => { ownScroll.current = true; }}
                    onPointerDown={() => { ownScroll.current = true; }}
                    onKeyDown={() => { ownScroll.current = true; }}
                    onScroll={({ currentTarget: at }) => {
                      following.current = at.scrollHeight - at.scrollTop - at.clientHeight < 80;
                      if (ownScroll.current && playhead) {
                        reading.current = currentInView();
                        setAway(!reading.current);
                      }
                    }}>
                    {rows.map((row) => row.kind === "pause" ? (
                      <PauseMark key={`pause-${row.at}`} at={row.at} length={row.length} live={isLive} />
                    ) : (
                      <TranscriptLine
                        key={row.id}
                        line={row}
                        speakers={speakers}
                        terms={terms}
                        active={active === row.id}
                        found={found >= 0 && active === row.id}
                        heard={row.id !== currentId ? undefined : playhead?.playing ? "playing" : "paused"}
                        citation={lineCitations.get(row.id)}
                        canPlay={!isLive}
                        liveTail={isLive && !overview.recording?.paused && row.id === lastLineId}
                        moving={moving === row.id}
                        play={play}
                        move={startMoving}
                        run={run}
                      />
                    ))}
                    {!lines.length && (
                      <p className="empty-transcript">
                        {isLive
                          ? overview.recording?.paused
                            ? "Nothing is being recorded. Resume to carry on."
                            : "Listening… speech appears here as people talk."
                          : meeting.state.kind === "processing"
                            ? "Still transcribing this meeting."
                            : "Nothing was said in this meeting."}
                      </p>
                    )}
                  </section>
                </div>

                {away && current && (
                  <div className="back-to-line">
                    <button type="button" className="btn primary" onClick={showCurrent}>Back to current line</button>
                  </div>
                )}
              </div>

              {viewingNotesTab && <NotesTabPanel {...notesProps} />}
              {!isLive && speakers.length > 0 && <SpeakersPanel speakers={speakers} lineById={lineById}
                meeting={meeting.id} playhead={playhead} hidden={!showSpeakers} openSource={openExampleSource} run={run} />}
            </div>

            {playhead && !isLive && (
              <PlayerBar
                key={exampleSegment ?? "meeting"}
                playhead={playhead}
                exampleName={speakers.find(speaker => speaker.id === playhead.example?.speaker)?.name}
                openSource={openExampleSource}
                end={detail.end}
                speed={overview.settings.playbackSpeed}
                activity={playerActivity}
                pinTimes={hasSearchHits ? hitTimes : citedTimes}
                pinKind={hasSearchHits ? "match" : "citation"}
                seek={seekPlayer}
                close={closePlayer}
                run={run}
              />
            )}
          </div>

          {isLive && overview.recording && (
            <LivePanel
              overview={overview}
              recording={overview.recording}
              run={run}
              openNotesSettings={() => openSettings("notes")}
            />
          )}
        </div>
      </div>

      {dockedNotes && (
        <NotesDock
          {...notesProps}
          open={notesOpen}
          width={notesWidth}
          min={notesMin}
          max={notesMax}
          resize={(width) => setNotesLayout((layout) => ({ ...layout, width: clampNotesWidth(width) }))}
          close={closeNotes}
        />
      )}
    </main>
  );
}
