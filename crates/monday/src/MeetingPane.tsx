import {
  AlertDialog, AlertDialogBackdrop, AlertDialogClose, AlertDialogContent, AlertDialogDescription, AlertDialogTitle,
} from "@ui-sdk/react/alert-dialog";
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { Check, ChevronDown, ChevronRight, ChevronUp, Clipboard, Clock3, Ellipsis, FileText, Mic, Pause, Play, Square, Users } from "lucide-react";
import { memo, useCallback, useLayoutEffect, useRef, useState } from "react";
import { api } from "./api";
import type { Detail, ExportFormat, Hit, LineVoice, Overview, Speaker, TranscriptRow } from "./bindings";
import { SpeakersDialog } from "./SpeakersDialog";
import { clock, day, Highlight, initials, stateLabel, time, tone, voiceKey } from "./text";

type Line = Extract<TranscriptRow, { kind: "line" }>;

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
};

export function MeetingPane({ overview, detail, query, hits, active, setActive, run, say }: Props) {
  const { meeting, speakers, rows } = detail;
  const isLive = overview.recording?.meeting === meeting.id;
  const title = isLive && detail.givenTitle === null ? "Live recording" : meeting.title;
  const state = stateLabel(meeting, overview.processing);
  const lines = rows.filter((row): row is Line => row.kind === "line");
  const voices = [...new Map(lines.map((line) => [voiceKey(line.voice), line])).values()];
  const deletable = meeting.state.kind !== "recording" && meeting.state.kind !== "processing";

  const [renaming, setRenaming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [editingSpeakers, setEditingSpeakers] = useState(false);
  const [moving, setMoving] = useState<number>();
  const [copied, setCopied] = useState(false);

  const pane = useRef<HTMLElement>(null);
  /** Whether the live transcript follows new lines. Scrolling up stops it. */
  const following = useRef(true);
  useLayoutEffect(() => {
    const element = pane.current;
    if (!element) return;
    const row = active === undefined ? null : element.querySelector(`[data-segment="${active}"]`);
    if (row) row.scrollIntoView({ block: "center" });
  }, [active]);
  useLayoutEffect(() => {
    const element = pane.current;
    if (element && isLive && following.current) element.scrollTop = element.scrollHeight;
  }, [rows, isLive]);

  function jumpTo(segment: number) {
    setActive(segment);
    pane.current?.querySelector(`[data-segment="${segment}"]`)?.scrollIntoView({ block: "nearest" });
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

  /** Plays a line, or stops the one playing. */
  const toggle = useCallback((segment: number, stop: boolean) => {
    run(stop ? api.stopPlayback() : api.play(meeting.id, segment));
  }, [meeting.id, run]);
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
                <MenuItem value="save">Save as…</MenuItem>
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

      <section ref={pane} className="transcript" aria-label="Transcript" tabIndex={0} onScroll={({ currentTarget: at }) => {
        following.current = at.scrollHeight - at.scrollTop - at.clientHeight < 80;
      }}>
        {rows.map((row) => row.kind === "pause"
          ? <PauseMark key={`pause-${row.at}`} at={row.at} length={row.length} live={isLive} />
          : <TranscriptLine key={row.id} line={row} speakers={speakers} query={query} active={active === row.id}
              playing={overview.playing === row.id} canPlay={!isLive} moving={moving === row.id}
              jump={jump} toggle={toggle} move={startMoving} run={run} />)}
        {!lines.length && <p className="empty-transcript">
          {isLive ? overview.recording?.paused ? "Nothing is being recorded. Resume to carry on." : "Listening… speech appears here as it is transcribed."
            : meeting.state.kind === "processing" ? "Still transcribing this meeting." : "Nothing was said in this meeting."}
        </p>}
      </section>

      <SpeakersDialog open={editingSpeakers} setOpen={setEditingSpeakers} speakers={speakers} run={run} />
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

type LineProps = {
  line: Line;
  speakers: readonly Speaker[];
  query: string;
  active: boolean;
  playing: boolean;
  canPlay: boolean;
  moving: boolean;
  jump: (segment: number) => void;
  toggle: (segment: number, stop: boolean) => void;
  move: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
};

const speakerOf = (voice: LineVoice) => (voice.kind === "remote" ? voice.speaker : null);

const TranscriptLine = memo(function TranscriptLine(props: LineProps) {
  const { line, speakers, query, active, playing, canPlay, moving, jump, toggle, move, run } = props;
  const current = speakerOf(line.voice);
  const others = speakers.filter(({ id }) => id !== current);
  const movable = line.voice.kind === "remote" && others.length > 0;
  return <article className="line" data-segment={line.id} data-active={active}>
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
    {canPlay && <button className="play" data-playing={playing} aria-label={playing ? "Stop playing" : `Play line at ${clock(line.at)}`} onClick={() => toggle(line.id, playing)}>
      {playing ? <Square size={12} fill="currentColor" /> : <Play size={13} fill="currentColor" />}
    </button>}
  </article>;
});
