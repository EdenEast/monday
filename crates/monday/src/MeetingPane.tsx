import {
  AlertDialog, AlertDialogBackdrop, AlertDialogClose, AlertDialogContent, AlertDialogDescription, AlertDialogTitle,
} from "@ui-sdk/react/alert-dialog";
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { Check, ChevronDown, ChevronRight, ChevronUp, Clipboard, Clock3, Ellipsis, FileText, Mic, PanelRight, Pause, Play, Users, X } from "lucide-react";
import { memo, useCallback, useLayoutEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { api } from "./api";
import type { Detail, ExportFormat, Hit, LineVoice, MeetingNotes, Overview, Speaker, TranscriptRow } from "./bindings";
import { PlayerBar, usePlayhead } from "./PlayerBar";
import { SpeakersDialog } from "./SpeakersDialog";
import { TemplateSelect } from "./Templates";
import { clock, day, Highlight, initials, stateLabel, time, tone, voiceKey } from "./text";

type Line = Extract<TranscriptRow, { kind: "line" }>;

export type NotesLayout = { open?: boolean; width?: number };

const minNotesWidth = 240;
const minSplitWidth = 608;
const dividerWidth = 8;

type Props = {
  overview: Overview;
  detail: Detail;
  query: string;
  /** This meeting's matches, in time order. */
  hits: readonly Hit[];
  active: number | undefined;
  setActive: (segment: number | undefined) => void;
  /** Runs a request, and shows why it failed. */
  run: (request: Promise<unknown>) => void;
  say: (message: string) => void;
  openSettings: () => void;
  notesLayout: NotesLayout;
  setNotesLayout: Dispatch<SetStateAction<NotesLayout>>;
};

export function MeetingPane({ overview, detail, query, hits, active, setActive, run, say, openSettings,
  notesLayout, setNotesLayout }: Props) {
  const { meeting, speakers, rows } = detail;
  const isLive = overview.recording?.meeting === meeting.id;
  const title = isLive && detail.givenTitle === null ? "Live recording" : meeting.title;
  const state = stateLabel(meeting, overview.processing);
  const lines = useMemo(() => rows.filter((row): row is Line => row.kind === "line"), [rows]);
  const voices = [...new Map(lines.map((line) => [voiceKey(line.voice), line])).values()];
  const deletable = meeting.state.kind !== "recording" && meeting.state.kind !== "processing";

  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [editingSpeakers, setEditingSpeakers] = useState(false);
  const [moving, setMoving] = useState<number>();
  const [copied, setCopied] = useState(false);
  const [rewriting, setRewriting] = useState(false);

  const { choice: provider, ollamaModel, recipient: notesRecipient, templates } = overview.settings.notes;
  // The one picked here, or the one its notes were written with, unless deleted since.
  const [pickedTemplate, setPickedTemplate] = useState<string>();
  const listed = (id: string | null | undefined) => templates.find((template) => template.id === id);
  const writtenWith = listed(detail.notes?.template);
  const template = (listed(pickedTemplate) ?? writtenWith)?.id ?? overview.settings.notes.template;
  const writingNotes = overview.writingNotes.includes(meeting.id);
  const notesError = overview.notesFailure?.meeting === meeting.id ? overview.notesFailure.error : undefined;
  const notesConfigured = provider !== "off" && (provider !== "ollama" || ollamaModel !== null);
  const notesAction = notesRecipient !== null
    ? `Send to ${provider === "claude" ? "Claude" : provider === "codex" ? "Codex" : "Ollama"}`
    : detail.notes ? "Rewrite notes" : "Write notes";
  const writeNotes = () => run(api.writeNotes(meeting.id, provider, template));

  const content = useRef<HTMLDivElement>(null);
  const notesToggle = useRef<HTMLButtonElement>(null);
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

  const canWriteNotes = meeting.state.kind === "ready" && lines.length > 0;
  const hasNotesPanel = canWriteNotes || detail.notes !== null || writingNotes || notesError !== undefined;
  const compactNotes = contentWidth < minSplitWidth;
  const notesOpen = hasNotesPanel && (notesLayout.open ?? !compactNotes);
  const notesMax = Math.max(0, contentWidth - dividerWidth);
  const notesMin = Math.min(minNotesWidth, notesMax);
  const clampNotesWidth = (width: number) => Math.min(notesMax, Math.max(notesMin, width));
  const notesWidth = clampNotesWidth(notesLayout.width ?? 320);
  const transcriptCovered = notesOpen && (compactNotes || notesWidth === notesMax);
  function closeNotes() {
    setNotesLayout((layout) => ({ ...layout, open: false }));
    notesToggle.current?.focus();
  }

  const pane = useRef<HTMLElement>(null);
  const focusSource = useRef(false);
  /** Whether the live transcript follows new lines. Scrolling up stops it. */
  const following = useRef(true);
  useLayoutEffect(() => {
    const element = pane.current;
    if (!element) return;
    const row = active === undefined ? null : element.querySelector<HTMLElement>(`[data-segment="${active}"]`);
    if (!row || transcriptCovered) return;
    ownScroll.current = true;
    row.scrollIntoView({ block: "center" });
    if (focusSource.current) {
      focusSource.current = false;
      row.focus({ preventScroll: true });
    }
  }, [active, transcriptCovered]);
  useLayoutEffect(() => {
    const element = pane.current;
    if (element && isLive && following.current) element.scrollTop = element.scrollHeight;
  }, [rows, isLive]);

  const playhead = overview.playhead?.meeting === meeting.id ? overview.playhead : null;
  // The line that started last, so there is one even while two people talk.
  const lineAt = useCallback((at: number) => lines.findLast((line) => line.at <= at)?.id, [lines]);
  const currentId = usePlayhead(playhead, lineAt);
  const current = lines.find(({ id }) => id === currentId);
  /** Whether the transcript moves with the audio. */
  const reading = useRef(true);
  /** Whether the last scroll was the person's, not the player's. */
  const ownScroll = useRef(false);
  const [away, setAway] = useState(false);

  function currentInView() {
    const row = pane.current?.querySelector(".line[data-current]")?.getBoundingClientRect();
    const view = pane.current?.getBoundingClientRect();
    if (!row || !view) return true;
    return row.bottom > view.top && row.top < view.bottom;
  }

  /** Scrolls to the line being heard, and stays with the audio from there. */
  function showCurrent() {
    reading.current = true;
    ownScroll.current = false;
    setAway(false);
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    pane.current?.querySelector(".line[data-current]")?.scrollIntoView({ block: "center", behavior: still ? "auto" : "smooth" });
  }

  useLayoutEffect(() => {
    if (currentId === undefined || transcriptCovered) return;
    // Scrolled away, until the audio catches up with what is on screen.
    if (reading.current || currentInView()) showCurrent();
    else setAway(true);
  }, [currentId, transcriptCovered]);

  function jumpTo(segment: number) {
    ownScroll.current = true;
    setActive(segment);
    pane.current?.querySelector(`[data-segment="${segment}"]`)?.scrollIntoView({ block: "nearest" });
  }

  function openSource(segment: number) {
    if (transcriptCovered) {
      focusSource.current = true;
      setNotesLayout((layout) => ({ ...layout, open: false }));
      setActive(segment);
    } else {
      jumpTo(segment);
    }
  }

  async function copy(format: ExportFormat) {
    await navigator.clipboard.writeText(await api.render(meeting.id, format));
    if (format === "text") {
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } else {
      say("Copied as Markdown.");
    }
  }

  async function save() {
    const path = await api.saveMeeting(meeting.id);
    if (path !== null) say(`Saved to ${path}.`);
  }

  const seek = useCallback((at: number, playing: boolean) => {
    reading.current = true;
    return api.seek(meeting.id, at, playing);
  }, [meeting.id]);
  /** Plays on from a line, or pauses or resumes the one being heard. */
  const play = useCallback((line: Line, heard: Heard) => {
    reading.current = true;
    run(heard === "playing" ? api.pausePlayback() : heard === "paused" ? api.resumePlayback() : seek(line.at, true));
  }, [seek, run]);
  function closePlayer() {
    run(api.stopPlayback());
    if (active === currentId) setActive(undefined);
    // The button pressed goes away with the player.
    pane.current?.focus({ preventScroll: true });
  }
  const startMoving = useCallback((segment: number) => setMoving((now) => (now === segment ? undefined : segment)), []);
  const jump = useCallback((segment: number) => setActive(segment), [setActive]);

  const found = hits.findIndex(({ segment }) => segment === active);
  function step(by: number) {
    const next = found < 0 ? hits.at(by > 0 ? 0 : -1) : hits[(found + by + hits.length) % hits.length];
    if (next) jumpTo(next.segment);
  }

  return (
    <main className="meeting-pane">
      <div className="detail-header">
        <div className="breadcrumb">Meetings <ChevronRight size={13} /> {isLive ? "Live" : meeting.title}</div>
        <div className="title-row">
          {renaming
            ? <TitleField title={detail.givenTitle ?? ""} placeholder={meeting.title} close={() => setRenaming(false)}
                save={(text) => run(api.renameMeeting(meeting.id, text))} />
            : <h1>{title}</h1>}
          <div className="title-actions">
            {hasNotesPanel && <button ref={notesToggle} className="secondary notes-toggle" aria-controls="meeting-notes"
              aria-expanded={notesOpen} onClick={() => setNotesLayout((layout) => ({ ...layout, open: !notesOpen }))}>
              <PanelRight size={15} aria-hidden="true" /> {notesOpen ? "Hide notes" : "Show notes"}
            </button>}
            {lines.length > 0 && <button className="secondary copy-button" onClick={() => run(copy("text"))}>
              {copied ? <Check size={15} /> : <Clipboard size={15} />}
              {copied ? "Copied" : "Copy transcript"}
            </button>}
            <Menu onAction={(value) => {
              if (value === "markdown") run(copy("markdown"));
              if (value === "save") run(save());
              if (value === "rename") setRenaming(true);
              if (value === "delete") setDeleting(true);
            }}>
              <MenuTrigger className="secondary icon-button" aria-label="Meeting actions"><Ellipsis size={16} /></MenuTrigger>
              <MenuContent className="menu">
                <MenuItem value="rename">Rename meeting</MenuItem>
                <MenuItem value="markdown">Copy as Markdown</MenuItem>
                {!overview.settings.mobile && <MenuItem value="save">Save as…</MenuItem>}
                <MenuSeparator />
                <MenuItem value="delete" disabled={!deletable} destructive>Delete meeting…</MenuItem>
              </MenuContent>
            </Menu>
          </div>
        </div>
        <div className="details">
          {isLive ? <><Mic size={15} /> {overview.recording?.paused ? "Paused · nothing is being recorded" : "Recording now"}</> : <>
            <span>{day(meeting.startedAt)}, {time(meeting.startedAt)}</span>
            {meeting.length !== null && <><span className="separator" /><Clock3 size={15} /> {clock(meeting.length)}
              {detail.paused > 0 && ` (${clock(detail.paused)} paused)`}</>}
            {voices.length > 0 && <><span className="separator" /> {voices.length} {voices.length === 1 ? "speaker" : "speakers"}</>}
            {state && <><span className="separator" /><span className="state" data-state={meeting.state.kind}>{state}</span></>}
          </>}
        </div>
        {meeting.state.kind === "interrupted" && <p className="callout">
          Monday stopped while this was recording. Finalise it to separate the speakers.
          <button className="secondary" onClick={() => run(api.processMeeting(meeting.id))}>Finalise</button>
        </p>}
        {meeting.state.kind === "failed" && <p className="callout">
          {meeting.state.error}
          <button className="secondary" onClick={() => run(api.processMeeting(meeting.id))}>Retry processing</button>
        </p>}
      </div>

      <div ref={content} className="meeting-content" data-overlay={compactNotes}>
        <div className="transcript-pane" inert={transcriptCovered}>
          <div className="transcript-toolbar">
            <h2><FileText size={16} /> Transcript</h2>
            {hits.length > 0 && <div className="matches" role="group" aria-label="Matching lines">
              <span>{found < 0 ? hits.length : `${found + 1} of ${hits.length}`} {hits.length === 1 ? "match" : "matches"}</span>
              <button onClick={() => step(-1)} aria-label="Previous match"><ChevronUp size={15} /></button>
              <button onClick={() => step(1)} aria-label="Next match"><ChevronDown size={15} /></button>
            </div>}
            <div className="speaker-tools" role="group" aria-label="Jump to speaker">
              {voices.map(({ voice, name }) => <button key={voiceKey(voice)} className="speaker-jump"
                onClick={() => {
                  const first = lines.find((line) => voiceKey(line.voice) === voiceKey(voice));
                  if (first) jumpTo(first.id);
                }} aria-label={`Jump to ${name}`} title={`Jump to ${name}`}>
                <span className={`avatar ${tone(voice, speakers)}`}>{initials(name)}</span>
              </button>)}
              {speakers.length > 0 && <button className="secondary speakers-button" onClick={() => setEditingSpeakers(true)}>
                <Users size={14} /> Speakers
              </button>}
            </div>
          </div>

          <section ref={pane} className="transcript" aria-label="Transcript" tabIndex={0}
            onWheel={() => { ownScroll.current = true; }} onTouchMove={() => { ownScroll.current = true; }}
            onPointerDown={() => { ownScroll.current = true; }} onKeyDown={() => { ownScroll.current = true; }}
            onScroll={({ currentTarget: at }) => {
              following.current = at.scrollHeight - at.scrollTop - at.clientHeight < 80;
              if (ownScroll.current && playhead) {
                reading.current = currentInView();
                setAway(!reading.current);
              }
            }}>
            {rows.map((row) => row.kind === "pause"
              ? <PauseMark key={`pause-${row.at}`} at={row.at} length={row.length} live={isLive} />
              : <TranscriptLine key={row.id} line={row} speakers={speakers} query={query} active={active === row.id}
                  heard={row.id !== currentId ? undefined : playhead?.playing ? "playing" : "paused"} canPlay={!isLive}
                  moving={moving === row.id} jump={jump} play={play} move={startMoving} run={run} />)}
            {!lines.length && <p className="empty-transcript">
              {isLive ? overview.recording?.paused ? "Nothing is being recorded. Resume to carry on." : "Listening… speech appears here as it is transcribed."
                : meeting.state.kind === "processing" ? "Still transcribing this meeting." : "Nothing was said in this meeting."}
            </p>}
          </section>
          {away && current && <div className="back-to-line">
            <button className="primary" onClick={showCurrent}>Back to current line</button>
          </div>}
        </div>
        {compactNotes && notesOpen && <button className="notes-scrim" tabIndex={-1} aria-label="Dismiss meeting notes" onClick={closeNotes} />}
        {hasNotesPanel && <div className="notes-dock" hidden={!notesOpen} style={{ width: notesWidth + dividerWidth }}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              closeNotes();
            }
          }}>
          <NotesResizeHandle width={notesWidth} min={notesMin} max={notesMax}
            resize={(width) => setNotesLayout((layout) => ({ ...layout, width: clampNotesWidth(width) }))} />
          <aside id="meeting-notes" className="notes-panel" aria-labelledby="meeting-notes-title">
            <header className="notes-header">
              <h2 id="meeting-notes-title">Meeting notes</h2>
              <button className="secondary icon-button" aria-label="Close meeting notes" onClick={closeNotes}><X size={15} /></button>
            </header>
            <div className="notes-body">
              <div className="notes-tools">
                {writingNotes ? <p role="status">Writing notes…</p> : canWriteNotes && (notesConfigured
                  ? <>
                      <TemplateSelect label="Notes template" settings={overview.settings.notes} value={template} choose={setPickedTemplate} />
                      <button className="secondary" onClick={() => detail.notes?.edited ? setRewriting(true) : writeNotes()}>{notesAction}</button>
                      {notesRecipient !== null && <p>Sends this transcript to {notesRecipient}.</p>}
                    </>
                  : <button className="secondary" onClick={openSettings}>Set up notes…</button>)}
                {notesError !== undefined && <p className="notes-error" role="alert">Could not write notes. {notesError}</p>}
              </div>
              {detail.notes ? <NotesContent notes={detail.notes} template={writtenWith?.name} lines={lines} openSource={openSource} />
                : <p className="notes-byline">No meeting notes yet.</p>}
            </div>
          </aside>
        </div>}
      </div>
      {playhead && <PlayerBar playhead={playhead} end={detail.end} name={current?.name}
        speed={overview.settings.playbackSpeed} seek={seek} close={closePlayer} run={run} />}

      <SpeakersDialog open={editingSpeakers} setOpen={setEditingSpeakers} speakers={speakers} run={run} />
      <AlertDialog open={rewriting} onOpenChange={setRewriting}>
        <AlertDialogBackdrop className="backdrop" />
        <AlertDialogContent className="dialog small" data-agent-hidden="">
          <AlertDialogTitle>Replace your edited notes?</AlertDialogTitle>
          <AlertDialogDescription>
            Writing new notes replaces your edits.
            {notesRecipient !== null && ` This sends the transcript to ${notesRecipient}.`}
          </AlertDialogDescription>
          <div className="dialog-actions">
            <AlertDialogClose className="secondary">Cancel</AlertDialogClose>
            <AlertDialogClose className="primary stop" disabled={writingNotes || !notesConfigured} onClick={writeNotes}>
              Replace notes
            </AlertDialogClose>
          </div>
        </AlertDialogContent>
      </AlertDialog>
      <AlertDialog open={deleting} onOpenChange={setDeleting}>
        <AlertDialogBackdrop className="backdrop" />
        <AlertDialogContent className="dialog small" data-agent-hidden="">
          <AlertDialogTitle>Delete “{meeting.title}”?</AlertDialogTitle>
          <AlertDialogDescription>Its transcript and audio are removed from this device. This cannot be undone.</AlertDialogDescription>
          <div className="dialog-actions">
            <AlertDialogClose className="secondary">Cancel</AlertDialogClose>
            <AlertDialogClose className="primary stop" onClick={() => run(api.deleteMeeting(meeting.id))}>Delete meeting</AlertDialogClose>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </main>
  );
}

function NotesResizeHandle({ width, min, max, resize }: {
  width: number; min: number; max: number; resize: (width: number) => void;
}) {
  const drag = useRef<{ x: number; width: number }>(null);
  return <div className="notes-resizer" role="separator" aria-orientation="vertical" aria-label="Resize meeting notes"
    aria-controls="meeting-notes" aria-valuemin={min} aria-valuemax={max} aria-valuenow={width}
    aria-valuetext={`${width} pixels`} tabIndex={0} style={{ width: dividerWidth }}
    onPointerDown={(event) => {
      if (!event.isPrimary || event.button !== 0) return;
      event.preventDefault();
      event.currentTarget.focus();
      event.currentTarget.setPointerCapture(event.pointerId);
      drag.current = { x: event.clientX, width };
    }}
    onPointerMove={(event) => {
      if (drag.current && event.currentTarget.hasPointerCapture(event.pointerId)) {
        resize(drag.current.width + drag.current.x - event.clientX);
      }
    }}
    onLostPointerCapture={() => { drag.current = null; }}
    onKeyDown={(event) => {
      const next = event.key === "ArrowLeft" ? width + 20
        : event.key === "ArrowRight" ? width - 20
        : event.key === "Home" ? min
        : event.key === "End" ? max : undefined;
      if (next === undefined) return;
      event.preventDefault();
      resize(next);
    }} />;
}

function NotesContent({ notes, template, lines, openSource }: {
  notes: MeetingNotes;
  template: string | undefined;
  lines: readonly Line[];
  openSource: (segment: number) => void;
}) {
  const byId = new Map(lines.map((line) => [line.id, line]));
  return <div className="notes-content">
    <p className="notes-byline">Written by {notes.author}{template !== undefined && `, ${template} template`}{notes.edited ? ", then edited" : ""}</p>
    {notes.sections.map(({ heading, items }) => <section key={heading}>
      <h3>{heading}</h3>
      <ul>{items.map(({ text, sources }, index) => {
        const cited = sources.map((id) => byId.get(id)).filter((line) => line !== undefined)
          .sort((a, b) => a.at - b.at);
        return <li key={index}>
          {text}
          <span className="note-sources">
            {cited.length === 0 ? "No transcript reference" : cited.map(({ id, at, name }) =>
              <button key={id} className="note-source" aria-label={`Show transcript at ${clock(at)}, ${name}`}
                onClick={() => openSource(id)}>{clock(at)}</button>)}
          </span>
        </li>;
      })}</ul>
    </section>)}
  </div>;
}

function TitleField({ title, placeholder, save, close }: {
  title: string; placeholder: string; save: (title: string) => void; close: () => void;
}) {
  const [text, setText] = useState(title);
  return <form className="title-form" onSubmit={(event) => { event.preventDefault(); save(text); close(); }}>
    <input className="title-field" aria-label="Meeting title" autoFocus value={text} placeholder={placeholder}
      onFocus={({ currentTarget }) => currentTarget.select()} onChange={({ currentTarget }) => setText(currentTarget.value)}
      onKeyDown={({ key }) => { if (key === "Escape") close(); }} />
    <button className="secondary" type="submit">Save</button>
    <button className="secondary" type="button" onClick={close}>Cancel</button>
  </form>;
}

function PauseMark({ at, length, live }: { at: number; length: number | null; live: boolean }) {
  return <div className="pause-mark">
    <span className="timestamp">{clock(at)}</span>
    <Pause size={13} aria-hidden="true" />
    {length !== null ? `Paused for ${clock(length)}` : live ? "Paused now" : "Paused until Monday stopped"}
  </div>;
}

/** How a line is being listened to, if it is the current one. */
type Heard = "playing" | "paused" | undefined;

type LineProps = {
  line: Line;
  speakers: readonly Speaker[];
  query: string;
  active: boolean;
  heard: Heard;
  canPlay: boolean;
  moving: boolean;
  jump: (segment: number) => void;
  play: (line: Line, heard: Heard) => void;
  move: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
};

const speakerOf = (voice: LineVoice) => (voice.kind === "remote" ? voice.speaker : null);

const TranscriptLine = memo(function TranscriptLine(props: LineProps) {
  const { line, speakers, query, active, heard, canPlay, moving, jump, play, move, run } = props;
  const playing = heard === "playing";
  const current = speakerOf(line.voice);
  const others = speakers.filter(({ id }) => id !== current);
  const movable = line.voice.kind === "remote" && others.length > 0;
  return <article className="line" tabIndex={-1} data-segment={line.id} data-active={active}
    data-current={heard} aria-current={heard !== undefined || undefined}>
    <button className="timestamp" aria-label={`Highlight line at ${clock(line.at)}`} onClick={() => jump(line.id)}>{clock(line.at)}</button>
    <span className={`avatar ${tone(line.voice, speakers)}`} aria-hidden="true">{initials(line.name)}</span>
    <div className="line-body">
      <h3>{movable
        ? <button className="speaker-name" title="Move this line to another speaker" aria-expanded={moving} onClick={() => move(line.id)}>{line.name}</button>
        : line.name}</h3>
      <p><Highlight text={line.text} query={query} /></p>
      {moving && <div className="move-to" role="group" aria-label="Move this line to">
        Move to {others.map(({ id, name }) => <button key={id} className="secondary" onClick={() => {
          run(api.moveSegment(line.id, id));
          move(line.id);
        }}>{name}</button>)}
        <button className="secondary" onClick={() => move(line.id)}>Cancel</button>
      </div>}
    </div>
    {canPlay && <button className="play" data-playing={playing} onClick={() => play(line, heard)}
      aria-label={playing ? "Pause" : heard === "paused" ? "Resume" : `Play from ${clock(line.at)}`}>
      {playing ? <Pause size={13} fill="currentColor" /> : <Play size={13} fill="currentColor" />}
    </button>}
  </article>;
});
