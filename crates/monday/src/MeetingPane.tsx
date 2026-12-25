import { Menu, MenuContent, MenuItem, MenuSeparator } from "@ui-sdk/react/menu";
import { Bookmark, ChevronDown, ChevronUp, Mic, Pause, Play, Search, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api } from "./api";
import type { Detail, Hit, Moment, Overview, Playhead, Redo, Term } from "./bindings";
import { MeetingHeader } from "./MeetingHeader";
import { Matches, MeetingNotes } from "./MeetingNotes";
import { StartDictation } from "./Dictation";
import { MyNotes } from "./NoteEditor";
import type { MentionPerson } from "./livePreview";
import { PlayerBar, usePlayhead } from "./PlayerBar";
import { RecordingDetails } from "./Recording";
import type { SettingsTab } from "./SettingsDialog";
import { SwipeHint, useShell, type Panel } from "./shell";
import { SidePanel, type Panels } from "./SidePanel";
import { SpeakersPanel, type PersonLink } from "./SpeakersPanel";
import { clock, displayName, percent, shortClock, speakerNameColor, speechName } from "./text";
import { MomentMark, PauseMark, TranscriptLine, type CiteKind, type Heard, type Line } from "./TranscriptLine";

const exactly = (at: number) => at;

/** How far down each meeting's note was read, to come back to. */
const readTo = new Map<number, number>();

/** The panels a meeting has. Speakers are found once it has been recorded. */
export function meetingPanels(detail: Detail, isLive: boolean): readonly Panel[] {
  return !isLive && detail.speakers.length > 0 ? ["transcript", "speakers"] : ["transcript"];
}

/** Puts a row in the middle of its scroller, or its first words at the top if it is taller. Moves nothing else. */
function scrollToRow(scroller: HTMLElement, row: Element, smooth = false) {
  const { top, height } = row.getBoundingClientRect();
  const at = top - scroller.getBoundingClientRect().top + scroller.scrollTop;
  const spare = Math.max(0, scroller.clientHeight - height);
  scroller.scrollTo({ top: at - spare / 2, behavior: smooth ? "smooth" : "auto" });
}

type Props = {
  overview: Overview;
  detail: Detail;
  query: string;
  /** What the search looks for, marked in the transcript and notes. */
  terms: readonly Term[];
  /** This meeting's matching lines, in time order. */
  hits: readonly Hit[];
  otherMatchCount: number;
  active: number | undefined;
  setActive: (segment: number | undefined) => void;
  /** Runs a request, and shows why it failed. */
  run: (request: Promise<unknown>) => void;
  say: (message: string) => void;
  openSettings: (tab?: SettingsTab) => void;
  close: () => void;
  panels: Panels;
  /** How many meetings have a speaker label, and how to see them in People. */
  personLink: PersonLink | undefined;
};

/** A meeting: its note in the main area, with the transcript and speakers as panels beside it. */
export function MeetingPane({
  overview, detail, query, terms, hits, otherMatchCount, active, setActive,
  run, say, openSettings, close, panels, personLink,
}: Props) {
  const { layout, covered } = useShell();
  const { meeting, speakers, moments, rows } = detail;
  const isLive = overview.recording?.meeting === meeting.id;
  const lines = useMemo(() => rows.filter((row): row is Line => row.kind === "line"), [rows]);
  const lineById = useMemo(() => new Map(lines.map((line) => [line.id, line])), [lines]);
  const mentionPeople = useMemo<readonly MentionPerson[]>(() => {
    const list: MentionPerson[] = speakers.map((s) => {
      const link = personLink?.(s.name);
      return {
        name: s.name,
        detail: link
          ? `${link.meetings} ${link.meetings === 1 ? "meeting" : "meetings"}`
          : "In this meeting",
        color: speakerNameColor({ kind: "remote", speaker: s.id }, speakers),
        open: link ? link.open : () => panels.show("speakers"),
      };
    });
    if (lines.some((l) => l.voice.kind === "me" && !l.dictation)) {
      list.push({ name: "You", detail: "In this meeting" });
    }
    return list;
  }, [speakers, lines, personLink, panels]);
  const momentAt = useMemo(() => new Map(moments.map((moment) => [moment.at, moment])), [moments]);

  // Line ringed in speaker colour via "Show in transcript", plus the speaker to return to.
  const [highlighted, setHighlighted] = useState<{ segment: number; speakerId: number }>();

  // Choosing lines to transcribe or detect speakers in again.
  const [picking, setPicking] = useState<Picking>();
  const [lineMenuFor, setLineMenuFor] = useState<number>();
  const [editing, setEditing] = useState<number>();
  const [activeMoment, setActiveMoment] = useState<number>();
  const [showDictation, setShowDictation] = useState(true);
  const stopEditing = useCallback(() => setEditing(undefined), []);
  useEffect(() => {
    setPicking(undefined);
    setEditing(undefined);
    setHighlighted(undefined);
    setActiveMoment(undefined);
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
  const [asking, setAsking] = useState<Redo>();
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
  const [listMatches, setListMatches] = useState(false);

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

  // The note comes back where it was left.
  const note = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const element = note.current;
    if (!element) return;
    element.scrollTop = readTo.get(meeting.id) ?? 0;
    return () => { readTo.set(meeting.id, element.scrollTop); };
  }, [meeting.id]);

  const canWriteNotes = !isLive && meeting.state.kind === "ready" && lines.some((line) => !line.dictation);
  const { view } = panels;
  const transcriptHidden = !view.shown.includes("transcript");

  const pane = useRef<HTMLElement>(null);
  const focusSource = useRef(false);
  /** The transcript is opening to show a chosen line. */
  const asked = useRef(false);
  const following = useRef(true);
  const ownScroll = useRef(false);

  useLayoutEffect(() => {
    const element = pane.current;
    if (!element) return;
    const row = active === undefined ? null : element.querySelector<HTMLElement>(`[data-segment="${active}"]`);
    if (!row || transcriptHidden) return;
    ownScroll.current = true;
    scrollToRow(element, row);
    if (focusSource.current) {
      focusSource.current = false;
      row.focus({ preventScroll: true });
    }
  }, [active, transcriptHidden]);

  useLayoutEffect(() => {
    const element = pane.current;
    if (!element || activeMoment === undefined || transcriptHidden) return;
    const row = element.querySelector<HTMLElement>(`[data-moment="${activeMoment}"]`);
    if (!row) return;
    ownScroll.current = true;
    scrollToRow(element, row);
    if (focusSource.current) {
      focusSource.current = false;
      row.focus({ preventScroll: true });
    }
  }, [activeMoment, transcriptHidden]);

  useLayoutEffect(() => {
    const element = pane.current;
    if (element && isLive && following.current) element.scrollTop = element.scrollHeight;
  }, [rows, isLive, transcriptHidden]);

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

  function showCurrent(smooth = true) {
    reading.current = true;
    ownScroll.current = false;
    setAway(false);
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const row = pane.current?.querySelector(".line[data-current]");
    if (pane.current && row) scrollToRow(pane.current, row, smooth && !still);
  }

  // Opening the transcript shows the line being played, however it was left.
  // Scrolling away while it is open is then kept.
  const wasHidden = useRef(true);
  useLayoutEffect(() => {
    const opened = wasHidden.current && !transcriptHidden;
    wasHidden.current = transcriptHidden;
    if (currentId === undefined || transcriptHidden || playhead?.example) return;
    // A line someone asked to see wins over the one being played.
    if (asked.current) {
      asked.current = false;
      return;
    }
    if (opened || reading.current || currentInView()) showCurrent(!opened);
    else setAway(true);
  }, [currentId, transcriptHidden, playhead?.example]);

  function jumpTo(segment: number) {
    ownScroll.current = true;
    setActiveMoment(undefined);
    setActive(segment);
    const row = pane.current?.querySelector(`[data-segment="${segment}"]`);
    if (pane.current && row) scrollToRow(pane.current, row);
  }

  /** Jumps to a marked moment in the transcript and moves the playhead without auto-playing (#108). */
  function jumpToMoment(moment: Moment) {
    reading.current = false;
    setActive(undefined);
    setActiveMoment(moment.id);
    if (transcriptHidden) {
      asked.current = true;
      focusSource.current = true;
      panels.show("transcript");
    } else {
      ownScroll.current = true;
      const row = pane.current?.querySelector(`[data-moment="${moment.id}"]`);
      if (pane.current && row) scrollToRow(pane.current, row);
    }
    if (!isLive && meeting.state.kind === "ready" && detail.end > 0) {
      const keepPlaying = Boolean(playhead && !playhead.example && playhead.playing);
      run(api.seek(meeting.id, moment.at, keepPlaying));
    }
  }

  function removeMoment(id: number) {
    if (activeMoment === id) setActiveMoment(undefined);
    run(api.deleteMoment(id));
  }

  /** Marks or unmarks a transcript line's start timestamp as a moment (#108). */
  const toggleLineMoment = useCallback((line: Line) => {
    const existing = momentAt.get(line.at);
    if (existing) {
      if (activeMoment === existing.id) setActiveMoment(undefined);
      run(api.deleteMoment(existing.id));
    } else {
      run(api.addMoment(meeting.id, line.at));
    }
  }, [momentAt, activeMoment, meeting.id, run]);

  const lineMenuLine = lineMenuFor === undefined ? undefined : lineById.get(lineMenuFor);
  const lineMenuMarked = lineMenuLine !== undefined && momentAt.has(lineMenuLine.at);

  /** Shows a line in the transcript, opening it first if it is hidden. */
  function openSource(segment: number) {
    if (!transcriptHidden) return jumpTo(segment);
    asked.current = true;
    focusSource.current = true;
    panels.show("transcript");
    setActive(segment);
  }

  // "Show in transcript" from Speakers: rings the line without moving playback.
  function openExampleSource(segment: number, speakerId: number) {
    reading.current = false;
    setHighlighted({ segment, speakerId });
    openSource(segment);
  }

  const seek = useCallback((at: number, playing: boolean) => {
    reading.current = true;
    setHighlighted(undefined);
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
  const highlightedSpeaker = highlighted ? speakers.find((s) => s.id === highlighted.speakerId) : undefined;
  // The two panels take turns where they share a place, so the line leads back to its speaker.
  const goBack = highlighted && highlightedSpeaker && view.tabs("transcript").includes("speakers");
  const exampleClip = highlighted && playhead?.example?.speaker === highlighted.speakerId ? playhead.example : null;

  // Nothing plays yet, but a recorded meeting can.
  const idle = !isLive && playhead === null && meeting.state.kind === "ready" && detail.end > 0;
  const player: Playhead | null = isLive ? null
    : playhead ?? (idle ? { meeting: meeting.id, at: 0, playing: false, example: null } : null);
  const transcriptButton = layout === "phone" && (
    <button type="button" className="btn transcript-pill" aria-expanded={!transcriptHidden} aria-controls="panel-transcript"
      onClick={() => (transcriptHidden ? panels.show("transcript") : panels.hide("transcript"))}>
      {isLive ? "Live transcript" : "Transcript"}
    </button>
  );
  const count = { speakers: speakers.length };
  const panelTitle = meeting.title || "Untitled meeting";
  const transcriptFooter = isLive
    ? overview.recording?.paused ? "Recording paused" : "Listening…"
    : lines.length > 0 ? "Select a line to jump to it." : "Waiting for recording";
  const speakersFooter = `${speakers.length} ${speakers.length === 1 ? "speaker" : "speakers"}`;

  return (
    <>
      <main className="main-col" inert={covered}>
        <div ref={note} className="note-scroll">
          <SwipeHint text="Swipe right for meetings, left for transcript." />
          <article className="note-doc">
            <MeetingHeader
              overview={overview}
              detail={detail}
              lines={lines}
              isLive={isLive}
              openSpeakers={() => panels.show("speakers")}
              close={close}
              asking={asking}
              ask={setAsking}
              run={run}
              say={say}
            />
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
            {!isLive && (
              <MeetingNotes
                overview={overview}
                detail={detail}
                lineById={lineById}
                terms={terms}
                currentId={currentId}
                playing={playhead?.playing ?? false}
                canWriteNotes={canWriteNotes}
                writing={writingNotes}
                error={notesError}
                openSource={openSource}
                openSettings={openSettings}
                run={run}
              />
            )}
            {moments.length > 0 && (
              <section className="moments-bar" aria-label="Marked moments">
                <div className="moments-head">
                  <Bookmark size={14} aria-hidden="true" />
                  <span>Marked moments</span>
                  <small>{moments.length}</small>
                </div>
                <div className="moments-list">
                  {moments.map((moment) => (
                    <span key={moment.id} className="moment-chip" data-active={activeMoment === moment.id || undefined}>
                      <button
                        type="button"
                        className="moment-chip-jump"
                        aria-label={`Jump to marked moment at ${clock(moment.at)}`}
                        onClick={() => jumpToMoment(moment)}
                      >
                        {clock(moment.at)}
                      </button>
                      <button
                        type="button"
                        className="moment-chip-del"
                        aria-label={`Remove mark at ${clock(moment.at)}`}
                        title="Remove mark"
                        onClick={() => removeMoment(moment.id)}
                      >
                        <X size={12} aria-hidden="true" />
                      </button>
                    </span>
                  ))}
                </div>
              </section>
            )}
            <MyNotes key={meeting.id} meeting={meeting.id} saved={detail.myNotes} people={mentionPeople}
              action={isLive && !overview.settings.mobile
                ? (box) => <StartDictation overview={overview} box={box} run={run} /> : undefined} />
            {isLive && overview.recording && (
              <RecordingDetails
                overview={overview}
                recording={overview.recording}
                lines={lines}
                run={run}
              />
            )}
          </article>
        </div>
        {player ? (
          <PlayerBar
            playhead={player}
            idle={idle}
            end={detail.end}
            speed={overview.settings.playbackSpeed}
            moments={moments}
            onSelectMoment={jumpToMoment}
            seek={seek}
            close={closePlayer}
            run={run}
          >
            {transcriptButton}
          </PlayerBar>
        ) : transcriptButton && <div className="note-acts">{transcriptButton}</div>}
      </main>

      <SidePanel id="transcript" panels={panels} count={count} about={panelTitle} footer={transcriptFooter}>
        {!isLive && meeting.state.kind === "ready" && (
          <div className="transcript-model">
            <span>{detail.speechModel !== null ? speechName(overview.models, detail.speechModel) : "Voice model not recorded"}</span>
            <button type="button" className="btn ghost sm" disabled={busy || picking !== undefined}
              onClick={() => setAsking("transcript")}>Transcribe again…</button>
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
            <button type="button" className="btn" aria-expanded={listMatches} onClick={() => setListMatches((on) => !on)}>
              {listMatches ? "Hide list" : "List"}
            </button>
            <button type="button" className="btn" aria-label="Previous match" title="Previous match" onClick={() => step(-1)}>
              <ChevronUp size={15} aria-hidden="true" />
            </button>
            <button type="button" className="btn" aria-label="Next match" title="Next match" onClick={() => step(1)}>
              <ChevronDown size={15} aria-hidden="true" />
            </button>
          </div>
        )}

        {hasSearchHits && listMatches && (
          <div className="match-list">
            <Matches hits={hits} speakers={speakers} lineById={lineById} active={active} otherMatchCount={otherMatchCount} openSource={openSource} />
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
                if (value === "mark") {
                  const line = lineById.get(lineMenuFor);
                  if (line) toggleLineMoment(line);
                }
                if (value === "edit") setEditing(lineMenuFor);
                if (value === "again") run(api.redo(meeting.id, "transcript", [lineMenuFor, lineMenuFor]));
                if (value === "from-here") setPicking({ redo: "transcript", first: lineMenuFor });
                if (value === "speakers-from-here") setPicking({ redo: "speakers", first: lineMenuFor });
              }}>
              {visibleRows.map((row) => row.kind === "pause" ? (
                <PauseMark key={`pause-${row.at}`} at={row.at} length={row.length} live={isLive} />
              ) : row.kind === "moment" ? (
                <MomentMark
                  key={`moment-${row.id}`}
                  id={row.id}
                  at={row.at}
                  active={activeMoment === row.id}
                  onSelect={() => jumpToMoment({ id: row.id, at: row.at })}
                  onDelete={() => removeMoment(row.id)}
                />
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
                  marked={momentAt.has(row.at)}
                  toggleMoment={picking ? undefined : toggleLineMoment}
                  editing={editing === row.id}
                  stopEditing={stopEditing}
                  play={play}
                  move={startMoving}
                  run={run}
                />
              ))}
              <MenuContent className="menu">
                <MenuItem value="mark">{lineMenuMarked ? "Remove moment" : "Mark moment"}</MenuItem>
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

        {away && current && !goBack && (
          <div className="back-to-line">
            <button type="button" className="btn primary" onClick={() => showCurrent()}>
              ↓ Back to playback · {displayName(current.name)}, {clock(current.at)}
            </button>
          </div>
        )}

        {goBack && (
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
            <button type="button" className="btn primary goback-btn" onClick={() => {
              setHighlighted(undefined);
              panels.show("speakers");
            }}>
              ← {highlightedSpeaker.name}
            </button>
          </div>
        )}
      </SidePanel>

      {view.has.includes("speakers") && (
        <SidePanel id="speakers" panels={panels} count={count} about={panelTitle} footer={speakersFooter}>
          <SpeakersPanel
            speakers={speakers}
            lines={lines}
            end={detail.end}
            lineById={lineById}
            meeting={meeting.id}
            playhead={playhead}
            meetingPlayerVisible={player !== null}
            personLink={personLink}
            openSource={openExampleSource}
            run={run}
          />
        </SidePanel>
      )}
    </>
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
