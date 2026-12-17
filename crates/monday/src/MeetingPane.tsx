import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { Menu, MenuContent, MenuItem, MenuSeparator } from "@ui-sdk/react/menu";
import { AlignLeft, ChevronDown, ChevronUp, FileText, Mic, Pause, Play, Search, Users } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { api } from "./api";
import type { Detail, Hit, Overview, Redo, Term } from "./bindings";
import { MeetingHeader, type MeetingTab } from "./MeetingHeader";
import { dividerWidth, Matches, NotesResizeHandle, NotesTabPanel } from "./NotesDock";
import { PlayerBar, usePlayhead } from "./PlayerBar";
import { LivePanel, RecordingControls } from "./Recording";
import type { SettingsTab } from "./SettingsDialog";
import { SpeakersPanel, type PersonLink } from "./SpeakersPanel";
import { clock, displayName, percent, shortClock } from "./text";
import { PauseMark, TranscriptLine, type CiteKind, type Heard, type Line } from "./TranscriptLine";

export type NotesLayout = { open?: boolean; width?: number };

const minNotesWidth = 280;
const minSplitWidth = 680;
const exactly = (at: number) => at;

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
  close: () => void;
  notesLayout: NotesLayout;
  setNotesLayout: Dispatch<SetStateAction<NotesLayout>>;
  sideToggleRef: RefObject<HTMLButtonElement | null>;
  /** Opens on Speakers, as when looking for speakers to name. */
  startOnSpeakers: boolean;
  /** How many meetings have a speaker label, and how to see them in People. */
  personLink: PersonLink | undefined;
};

export function MeetingPane({
  overview, detail, query, terms, hits, noteMatches, otherMatchCount, active, setActive,
  run, say, openSettings, browse, close, notesLayout, setNotesLayout, sideToggleRef, startOnSpeakers, personLink,
}: Props) {
  const { meeting, speakers, rows } = detail;
  const isLive = overview.recording?.meeting === meeting.id;
  const lines = useMemo(() => rows.filter((row): row is Line => row.kind === "line"), [rows]);
  const lineById = useMemo(() => new Map(lines.map((line) => [line.id, line])), [lines]);

  // Phone tab state (Transcript | Notes | Speakers | Sources).
  const [tab, setTab] = useState<MeetingTab>(startOnSpeakers ? "speakers" : "transcript");
  // Desktop right-panel active tab: Matches (when searching), Notes, or Speakers.
  const [sideTab, setSideTab] = useState<"matches" | "notes" | "speakers">(startOnSpeakers ? "speakers" : "notes");
  // Line ringed in speaker colour via "Show in transcript", plus the speaker to return to on phone.
  const [highlighted, setHighlighted] = useState<{ segment: number; speakerId: number }>();

  // Choosing lines to transcribe or detect speakers in again.
  const [picking, setPicking] = useState<Picking>();
  const [lineMenuFor, setLineMenuFor] = useState<number>();
  const [editing, setEditing] = useState<number>();
  const [showDictation, setShowDictation] = useState(true);
  const stopEditing = useCallback(() => setEditing(undefined), []);
  useEffect(() => {
    setPicking(undefined);
    setEditing(undefined);
    setHighlighted(undefined);
    setShowDictation(true);
  }, [meeting.id]);

  const dictationCount = useMemo(() => lines.filter((line) => line.dictation).length, [lines]);
  const visibleRows = useMemo(
    () => (showDictation || dictationCount === 0
      ? rows
      : rows.filter((row) => row.kind !== "line" || !row.dictation)),
    [rows, showDictation, dictationCount],
  );
  useEffect(() => {
    if (!showDictation && active !== undefined && lineById.get(active)?.dictation) {
      setShowDictation(true);
    }
  }, [active, lineById, showDictation]);

  const busy = overview.redoing.some((r) => r.meeting === meeting.id);
  const lineActions = !isLive && meeting.state.kind === "ready" && !busy && !picking;
  const picked = useMemo(() => {
    if (picking?.first === undefined) return [];
    const from = lines.findIndex((line) => line.id === picking.first);
    const to = picking.toEnd ? lines.length - 1
      : picking.last === undefined ? from : lines.findIndex((line) => line.id === picking.last);
    if (from < 0 || to < 0) return [];
    return lines.slice(Math.min(from, to), Math.max(from, to) + 1);
  }, [picking, lines]);
  const pickedIds = useMemo(() => new Set(picked.map((line) => line.id)), [picked]);
  const pickLine = useCallback((segment: number) => setPicking((now) => {
    if (!now) return now;
    const { redo, first, last, toEnd } = now;
    return first === undefined || last !== undefined || toEnd ? { redo, toEnd, first: segment } : { ...now, last: segment };
  }), []);
  const pickedFirst = picked.at(0);
  const pickedLast = picked.at(-1);
  function redoPicked() {
    if (picking && pickedFirst && pickedLast) run(api.redo(meeting.id, picking.redo, [pickedFirst.id, pickedLast.id]));
    setPicking(undefined);
  }

  const [moving, setMoving] = useState<number>();
  const hasSearchHits = query.trim().length > 0 && hits.length > 0;
  const notesOnly = query.trim().length > 0 && hits.length === 0 && noteMatches > 0;
  useEffect(() => {
    if (query) {
      setTab(notesOnly ? "notes" : "transcript");
      if (hasSearchHits) setSideTab("matches");
      else if (notesOnly) setSideTab("notes");
    }
  }, [query, hasSearchHits, notesOnly]);

  const writingNotes = overview.writingNotes.includes(meeting.id);
  const notesError = overview.notesFailure?.meeting === meeting.id ? overview.notesFailure.error : undefined;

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

  const canWriteNotes = !isLive && meeting.state.kind === "ready" && lines.some((line) => !line.dictation);
  const hasNotesPanel = !isLive && (
    canWriteNotes || meeting.state.kind === "processing" || detail.notes !== null
    || writingNotes || notesError !== undefined || hasSearchHits || notesOnly
  );
  const hasSpeakersPanel = !isLive && speakers.length > 0;
  const hasSidePanel = hasNotesPanel || hasSpeakersPanel;
  const measured = contentWidth > 0;
  const compact = measured && contentWidth < minSplitWidth;
  const dockedDesktop = measured && !compact;
  const sideOpen = dockedDesktop && hasSidePanel && (notesLayout.open ?? true);

  // Resolve the active right-panel tab to one that exists for this meeting.
  const activeSideTab: "matches" | "notes" | "speakers" =
    sideTab === "matches" && hasSearchHits ? "matches"
      : sideTab === "speakers" && hasSpeakersPanel ? "speakers"
        : hasNotesPanel ? "notes" : "speakers";

  const notesMax = Math.max(0, contentWidth - dividerWidth);
  const notesMin = Math.min(minNotesWidth, notesMax);
  const clampNotesWidth = (width: number) => Math.min(notesMax, Math.max(notesMin, width));
  const defaultSideWidth = activeSideTab === "speakers" ? 400 : 360;
  const sideWidth = clampNotesWidth(notesLayout.width ?? defaultSideWidth);
  const transcriptCovered = sideOpen && sideWidth === notesMax;

  const viewingNotesTab = compact && !isLive && tab === "notes";
  const viewingSpeakersTab = compact && !isLive && tab === "speakers" && speakers.length > 0;
  const viewingSourcesTab = compact && isLive && tab === "sources";
  const behindTranscript = viewingNotesTab || viewingSpeakersTab || viewingSourcesTab;

  useEffect(() => {
    if (!compact && tab !== "transcript") setTab("transcript");
  }, [compact, tab]);

  const refocusToggle = useRef(false);
  function closeSide() {
    refocusToggle.current = true;
    setNotesLayout((layout) => ({ ...layout, open: false }));
  }
  useLayoutEffect(() => {
    if (sideOpen || !refocusToggle.current) return;
    refocusToggle.current = false;
    sideToggleRef.current?.focus();
  }, [sideOpen, sideToggleRef]);

  const pane = useRef<HTMLElement>(null);
  const focusSource = useRef(false);
  const following = useRef(true);
  const ownScroll = useRef(false);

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
  // When an example plays, keep the reading band on the meeting's paused line if returnTo is set.
  const meetingLineId = useMemo(() => {
    if (!playhead) return undefined;
    if (playhead.example) {
      return playhead.example.returnTo !== null ? lineAt(playhead.example.returnTo) : undefined;
    }
    return playedLine;
  }, [playhead, playedLine, lineAt]);
  const currentId = meetingLineId;
  const current = currentId === undefined ? undefined : lineById.get(currentId);
  const reading = useRef(true);
  const [away, setAway] = useState(false);
  const exampleAt = usePlayhead(playhead?.example ? playhead : null, exactly) ?? playhead?.at ?? 0;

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
    pane.current?.querySelector(`[data-segment="${segment}"]`)?.scrollIntoView({ block: "center" });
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

  // "Show in transcript" from Speakers: rings the line without moving playback.
  function openExampleSource(segment: number, speakerId: number) {
    reading.current = false;
    setHighlighted({ segment, speakerId });
    if (compact) {
      focusSource.current = true;
      setTab("transcript");
      setActive(segment);
    } else {
      ownScroll.current = true;
      setActive(segment);
      pane.current?.querySelector(`[data-segment="${segment}"]`)?.scrollIntoView({ block: "center" });
    }
  }

  const seek = useCallback((at: number, playing: boolean) => {
    reading.current = true;
    return api.seek(meeting.id, at, playing);
  }, [meeting.id]);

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
  const found = hits.findIndex(({ segment }) => segment === active);

  function step(by: number) {
    const next = found < 0 ? hits.at(by > 0 ? 0 : -1) : hits[(found + by + hits.length) % hits.length];
    if (next) jumpTo(next.segment);
  }

  const lastLineId = lines.at(-1)?.id;
  const proc = overview.processing.find((p) => p.meeting === meeting.id);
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

  const showPlayer = playhead !== null && !isLive;
  const highlightedSpeaker = highlighted ? speakers.find((s) => s.id === highlighted.speakerId) : undefined;
  const phoneGoBack = compact && highlighted && highlightedSpeaker && tab === "transcript";
  const exampleClip = highlighted && playhead?.example?.speaker === highlighted.speakerId ? playhead.example : null;

  return (
    <main ref={content} className="meeting-pane">
      <div className="meeting-main" inert={transcriptCovered}>
        <MeetingHeader
          overview={overview}
          detail={detail}
          lines={lines}
          isLive={isLive}
          openSpeakers={() => {
            if (compact) {
              setTab("speakers");
            } else {
              setSideTab("speakers");
              setNotesLayout((layout) => ({ ...layout, open: true }));
            }
          }}
          browse={browse}
          close={close}
          run={run}
          say={say}
        />

        <div className={isLive && dockedDesktop ? "meeting-content live-split" : "meeting-content"}>
          <div className="transcript-pane">
            <div className="transcript-stack">
              <div className="transcript-view" inert={behindTranscript} data-behind={behindTranscript || undefined}>
                {meeting.state.kind === "processing" && (
                  <div className="proc" role="status">
                    <div className="proc-row">
                      <strong>Finding who said what</strong>
                      <span>
                        {proc ? `${percent(proc.progress)} · ` : ""}You can read now.
                      </span>
                    </div>
                    <div className="pbar">
                      <i style={{ width: `${Math.round((proc?.progress ?? 0.15) * 100)}%` }} />
                    </div>
                  </div>
                )}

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

                {picking && (
                  <PickBar picking={picking} count={picked.length} from={pickedFirst?.at}
                    setToEnd={(toEnd) => setPicking({ ...picking, toEnd })}
                    cancel={() => setPicking(undefined)} confirm={redoPicked} />
                )}

                {dictationCount > 0 && (
                  <div className="findbar" role="group" aria-label="Dictation filter">
                    <Mic size={15} aria-hidden="true" />
                    <span>
                      {dictationCount} {dictationCount === 1 ? "dictation line" : "dictation lines"}
                      {!showDictation && " hidden"}
                    </span>
                    <span className="sp" />
                    <button
                      type="button"
                      className="btn"
                      aria-pressed={!showDictation}
                      onClick={() => setShowDictation((shown) => !shown)}
                    >
                      {showDictation ? "Hide dictation" : "Show dictation"}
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
                      if (ownScroll.current && playhead && !playhead.example) {
                        reading.current = currentInView();
                        setAway(!reading.current);
                      }
                    }}>
                    <Menu
                      onPayloadChange={(payload) => setLineMenuFor(typeof payload === "number" ? payload : undefined)}
                      onAction={(value) => {
                        if (lineMenuFor === undefined) return;
                        if (value === "edit") setEditing(lineMenuFor);
                        if (value === "again") run(api.redo(meeting.id, "transcript", [lineMenuFor, lineMenuFor]));
                        if (value === "from-here") setPicking({ redo: "transcript", first: lineMenuFor });
                        if (value === "speakers-from-here") setPicking({ redo: "speakers", first: lineMenuFor });
                      }}>
                      {visibleRows.map((row) => row.kind === "pause" ? (
                        <PauseMark key={`pause-${row.at}`} at={row.at} length={row.length} live={isLive} />
                      ) : (
                        <TranscriptLine
                          key={row.id}
                          line={row}
                          speakers={speakers}
                          terms={terms}
                          active={active === row.id}
                          found={found >= 0 && active === row.id}
                          highlighted={highlighted?.segment === row.id}
                          heard={row.id !== currentId ? undefined : (!playhead?.example && playhead?.playing) ? "playing" : "paused"}
                          citation={lineCitations.get(row.id)}
                          canPlay={!isLive}
                          liveTail={isLive && !overview.recording?.paused && row.id === lastLineId}
                          moving={moving === row.id}
                          pick={picking ? pickLine : undefined}
                          picked={pickedIds.has(row.id)}
                          hasMenu={lineActions}
                          editing={editing === row.id}
                          stopEditing={stopEditing}
                          play={play}
                          move={startMoving}
                          run={run}
                        />
                      ))}
                      <MenuContent className="menu">
                        <MenuItem value="edit">Edit text</MenuItem>
                        <MenuSeparator />
                        <MenuItem value="again" disabled={!overview.models.ready}>Transcribe this line again</MenuItem>
                        <MenuItem value="from-here" disabled={!overview.models.ready}>Transcribe from here…</MenuItem>
                        <MenuItem value="speakers-from-here" disabled={!overview.models.ready}>
                          Detect speakers from here…
                        </MenuItem>
                      </MenuContent>
                    </Menu>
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

                {away && current && !phoneGoBack && (
                  <div className="back-to-line">
                    <button type="button" className="btn primary" onClick={showCurrent}>
                      ↓ Back to playback · {displayName(current.name)}, {clock(current.at)}
                    </button>
                  </div>
                )}

                {phoneGoBack && (
                  <div className="goback-strip">
                    {exampleClip && (
                      <>
                        <button
                          type="button"
                          className="ex-play"
                          aria-label={playhead?.playing ? "Pause example" : "Play example"}
                          onClick={() => run(playhead?.playing ? api.pausePlayback() : api.resumePlayback())}
                        >
                          {playhead?.playing
                            ? <Pause size={15} fill="currentColor" aria-hidden="true" />
                            : <Play size={15} fill="currentColor" style={{ marginLeft: 1 }} aria-hidden="true" />}
                        </button>
                        <span className="muted goback-time">
                          Example {shortClock(Math.max(0, exampleAt - exampleClip.clip.at))} of {shortClock(Math.max(1000, exampleClip.clip.end - exampleClip.clip.at))}
                        </span>
                      </>
                    )}
                    <button type="button" className="btn primary goback-btn" onClick={() => setTab("speakers")}>
                      ← {highlightedSpeaker.name}
                    </button>
                  </div>
                )}
              </div>

              {viewingNotesTab && <NotesTabPanel {...notesProps} />}
              {compact && !isLive && speakers.length > 0 && (
                <SpeakersPanel
                  speakers={speakers}
                  lines={lines}
                  end={detail.end}
                  lineById={lineById}
                  meeting={meeting.id}
                  playhead={playhead}
                  meetingPlayerVisible={showPlayer}
                  hidden={!viewingSpeakersTab}
                  personLink={personLink}
                  openSource={openExampleSource}
                  run={run}
                />
              )}
              {viewingSourcesTab && overview.recording && (
                <LivePanel
                  overview={overview}
                  recording={overview.recording}
                  lines={lines}
                  run={run}
                  openNotesSettings={() => openSettings("notes")}
                />
              )}
            </div>

            {showPlayer && (
              <PlayerBar
                playhead={playhead}
                end={detail.end}
                speed={overview.settings.playbackSpeed}
                seek={seek}
                close={closePlayer}
                run={run}
              />
            )}

            {compact && isLive && overview.recording && (
              <div className="rbar" role="group" aria-label="Recording controls">
                <RecordingControls recording={overview.recording} run={run} iconSize={15} />
              </div>
            )}

            {compact && (
              <nav className="ptabs-bar" aria-label="Meeting sections">
                <button type="button" className={tab === "transcript" ? "ptab on" : "ptab"} onClick={() => setTab("transcript")}>
                  <AlignLeft size={18} aria-hidden="true" />
                  <span>Transcript</span>
                </button>
                {isLive ? (
                  <button type="button" className={tab === "sources" ? "ptab on" : "ptab"} onClick={() => setTab("sources")}>
                    <Mic size={18} aria-hidden="true" />
                    <span>Sources</span>
                  </button>
                ) : (
                  <>
                    {hasNotesPanel && (
                      <button type="button" className={tab === "notes" ? "ptab on" : "ptab"} onClick={() => setTab("notes")}>
                        <FileText size={18} aria-hidden="true" />
                        <span>Notes</span>
                      </button>
                    )}
                    {speakers.length > 0 && (
                      <button type="button" className={tab === "speakers" ? "ptab on" : "ptab"} onClick={() => setTab("speakers")}>
                        <Users size={18} aria-hidden="true" />
                        <span>Speakers</span>
                      </button>
                    )}
                  </>
                )}
              </nav>
            )}
          </div>

          {isLive && dockedDesktop && overview.recording && (
            <LivePanel
              overview={overview}
              recording={overview.recording}
              lines={lines}
              run={run}
              openNotesSettings={() => openSettings("notes")}
            />
          )}
        </div>
      </div>

      {dockedDesktop && hasSidePanel && (
        <div
          id="meeting-side-panel"
          className="notes-dock side-dock"
          hidden={!sideOpen}
          style={{ width: sideWidth + dividerWidth }}
          onKeyDown={(event) => {
            if (event.key === "Escape" && !event.defaultPrevented) {
              event.stopPropagation();
              closeSide();
            }
          }}
        >
          <NotesResizeHandle
            width={sideWidth}
            min={notesMin}
            max={notesMax}
            resize={(width) => setNotesLayout((layout) => ({ ...layout, width: clampNotesWidth(width) }))}
          />
          <Tabs className="side-dock-inner" value={activeSideTab} onValueChange={(value) => { if (value) setSideTab(value); }}>
            <TabsList className="side-tabs" aria-label="Right panel">
              {hasSearchHits && (
                <TabsTab className="side-tab" value="matches">
                  Matches <span className="n">{hits.length}</span>
                </TabsTab>
              )}
              {hasNotesPanel && (
                <TabsTab className="side-tab" value="notes">
                  Notes {noteMatches > 0 && <span className="n">{noteMatches}</span>}
                </TabsTab>
              )}
              {hasSpeakersPanel && (
                <TabsTab className="side-tab" value="speakers">
                  Speakers <span className="n">{speakers.length}</span>
                </TabsTab>
              )}
            </TabsList>
            {hasSearchHits && (
              <TabsPanel keepMounted value="matches" className="notes-body">
                <Matches hits={hits} lineById={lineById} active={active} otherMatchCount={otherMatchCount} openSource={openSource} />
              </TabsPanel>
            )}
            {hasNotesPanel && (
              <TabsPanel keepMounted value="notes" className="side-tab-content">
                {activeSideTab === "notes" && <NotesTabPanel {...notesProps} hideHeader />}
              </TabsPanel>
            )}
            {hasSpeakersPanel && (
              <TabsPanel value="speakers" className="side-tab-content" keepMounted>
                <SpeakersPanel
                  speakers={speakers}
                  lines={lines}
                  end={detail.end}
                  lineById={lineById}
                  meeting={meeting.id}
                  playhead={playhead}
                  meetingPlayerVisible={showPlayer}
                  hidden={activeSideTab !== "speakers"}
                  embedded
                  personLink={personLink}
                  openSource={openExampleSource}
                  run={run}
                />
              </TabsPanel>
            )}
          </Tabs>
        </div>
      )}
    </main>
  );
}

type Picking = { redo: Redo; first?: number; last?: number; toEnd?: boolean };

/** Says which lines are chosen to do again, with "To the end" and the buttons that act on them. */
function PickBar({ picking, count, from, setToEnd, cancel, confirm }: {
  picking: Picking;
  /** How many lines are chosen. */
  count: number;
  /** When the first chosen line starts. */
  from: number | undefined;
  setToEnd: (toEnd: boolean) => void;
  cancel: () => void;
  confirm: () => void;
}) {
  const speakers = picking.redo === "speakers";
  const lines = <b>{count} {count === 1 ? "line" : "lines"}</b>;
  const span = <>from {from === undefined ? "" : clock(from)}{picking.toEnd ? " to the end" : ""}</>;
  const message = from === undefined
    ? speakers ? "Choose the first line to detect speakers in." : "Choose the first line to transcribe again."
    : picking.last === undefined && !picking.toEnd
      ? <>Choose the last line, or {speakers ? "detect speakers in" : "transcribe"} the line at <b>{clock(from)}</b> on its own.</>
      : speakers ? <>Detect speakers in {lines}, {span}.</> : <>Transcribe {lines} again, {span}.</>;
  return (
    <div className="findbar pickbar" role="group"
      aria-label={speakers ? "Choose lines to detect speakers in" : "Choose lines to transcribe again"}>
      <span aria-live="polite">{message}</span>
      <span className="sp" />
      <label className="pick-end">
        <input type="checkbox" checked={picking.toEnd ?? false} onChange={({ currentTarget }) => setToEnd(currentTarget.checked)} />
        To the end
      </label>
      <button type="button" className="btn" onClick={cancel}>Cancel</button>
      <button type="button" className="btn primary" disabled={from === undefined} onClick={confirm}>
        {speakers ? "Detect speakers" : "Transcribe again"}
      </button>
    </div>
  );
}
