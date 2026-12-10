import { MenuTrigger } from "@ui-sdk/react/menu";
import { Check, Ellipsis, Flag, Pause, Play } from "lucide-react";
import { memo, useState } from "react";
import { api } from "./api";
import type { LineVoice, NoteKind, Speaker, Term, TranscriptRow } from "./bindings";
import { clock, displayName, Highlight, initials, tone } from "./text";

export type Line = Extract<TranscriptRow, { kind: "line" }>;
/** The note kinds a transcript line is tagged with when a note cites it. */
export type CiteKind = Exclude<NoteKind, "summary">;

export function PauseMark({ at, length, live }: { at: number; length: number | null; live: boolean }) {
  return (
    <div className="pause-mark">
      <span className="pmark">
        <Pause size={12} strokeWidth={2.5} aria-hidden="true" />
        {length !== null
          ? `Paused for ${clock(length)} at ${clock(at)}`
          : live ? "Paused here" : `Paused at ${clock(at)}`}
      </span>
    </div>
  );
}

/** Whether a line is the one being listened to, and how. */
export type Heard = "playing" | "paused" | undefined;

type LineProps = {
  line: Line;
  speakers: readonly Speaker[];
  /** What a search looks for, marked in the text. */
  terms: readonly Term[];
  active: boolean;
  found: boolean;
  heard: Heard;
  citation: CiteKind | undefined;
  canPlay: boolean;
  liveTail: boolean;
  moving: boolean;
  /** Set while choosing lines to transcribe again: the line is then only chosen, not played or moved. */
  pick: ((segment: number) => void) | undefined;
  /** Among the lines chosen. */
  picked: boolean;
  /** Shows the button for the line's menu, which the transcript holds for every line. */
  hasMenu: boolean;
  /** Its text is open for editing. */
  editing: boolean;
  /** Ends editing. */
  stopEditing: () => void;
  play: (line: Line, heard: Heard) => void;
  move: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
};

const speakerOf = (voice: LineVoice) => (voice.kind === "remote" ? voice.speaker : null);

export const TranscriptLine = memo(function TranscriptLine(props: LineProps) {
  const {
    line, speakers, terms, active, found, heard, citation, liveTail, moving, pick, picked, hasMenu, editing, stopEditing, play, move, run,
  } = props;
  const canPlay = props.canPlay && !pick;
  const playing = heard === "playing";
  const current = speakerOf(line.voice);
  const others = speakers.filter(({ id }) => id !== current);
  const movable = !pick && line.voice.kind === "remote" && others.length > 0;
  const name = displayName(line.name);

  return (
    <article className="line" tabIndex={-1} data-segment={line.id} data-active={active}
      data-found={found} data-current={heard} data-picked={picked || undefined} aria-current={heard !== undefined || undefined}>
      {pick && (
        // Covers the row, so a click anywhere on it chooses the line.
        <button type="button" className="pick-row" aria-pressed={picked}
          aria-label={`Choose the line at ${clock(line.at)}`} onClick={() => pick(line.id)} />
      )}
      <span className={`av ${tone(line.voice, speakers)}`} aria-hidden="true">{initials(line.name)}</span>

      <div className="line-head">
        <span className="who">
          {movable ? (
            <button type="button" className="speaker-name" title="Move this line to another speaker"
              aria-expanded={moving} onClick={() => move(line.id)}>
              {name}
            </button>
          ) : name}
        </span>

        {canPlay ? (
          <button type="button" className="ts play" data-playing={playing} onClick={() => play(line, heard)}
            aria-label={playing ? "Pause" : heard === "paused" ? "Resume" : `Play from ${clock(line.at)}`}>
            {playing
              ? <Pause size={10} strokeWidth={3} aria-hidden="true" />
              : <Play size={10} fill="currentColor" aria-hidden="true" />}
            {clock(line.at)}
          </button>
        ) : (
          <span className="ts static">{clock(line.at)}</span>
        )}

        {heard !== undefined && (
          <span className="now">
            {playing && (
              <span className="eq" aria-hidden="true">
                <i style={{ height: "60%" }} />
                <i style={{ height: "100%" }} />
                <i style={{ height: "40%" }} />
              </span>
            )}
            {playing ? "Playing" : "Paused"}
          </span>
        )}

        {hasMenu && !editing && (
          <MenuTrigger payload={line.id} className="icon-btn line-menu" aria-label={`Actions for the line at ${clock(line.at)}`}
            title="Edit or transcribe again">
            <Ellipsis size={16} aria-hidden="true" />
          </MenuTrigger>
        )}
      </div>

      {citation && (
        <div className="line-cites">
          <span className="tag">
            {citation === "decision"
              ? <><Flag size={11} strokeWidth={2.2} aria-hidden="true" /> Decision</>
              : <><Check size={11} strokeWidth={2.4} aria-hidden="true" /> Action</>}
          </span>
        </div>
      )}

      <div className="line-body">
        {editing ? (
          <LineEditor line={line} close={stopEditing} save={(text) => run(api.editSegment(line.id, text))} />
        ) : (
          <p>
            <Highlight text={line.text} terms={terms} />
            {liveTail && <span className="caret" aria-hidden="true" />}
          </p>
        )}
        {moving && (
          <div className="move-to" role="group" aria-label="Move this line to">
            <span>Move to</span>
            {others.map(({ id, name }) => (
              <button key={id} type="button" className="btn" onClick={() => {
                run(api.moveSegment(line.id, id));
                move(line.id);
              }}>{name}</button>
            ))}
            <button type="button" className="btn ghost" onClick={() => move(line.id)}>Cancel</button>
          </div>
        )}
      </div>
    </article>
  );
});

/** The line's text in a box to correct it. Enter saves; Shift+Enter starts a new line; Escape cancels. */
function LineEditor({ line, save, close }: { line: Line; save: (text: string) => void; close: () => void }) {
  const [text, setText] = useState(line.text);
  const blank = text.trim() === "";
  function submit() {
    if (blank) return;
    if (text.trim() !== line.text) save(text);
    close();
  }
  return (
    <form className="line-edit" onSubmit={(event) => { event.preventDefault(); submit(); }}>
      <textarea aria-label={`Text of the line at ${clock(line.at)}`} autoFocus rows={3} value={text}
        onFocus={({ currentTarget }) => currentTarget.setSelectionRange(text.length, text.length)}
        onChange={({ currentTarget }) => setText(currentTarget.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") { event.preventDefault(); close(); }
          if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); submit(); }
        }} />
      <div className="line-edit-actions">
        <button type="submit" className="btn primary" disabled={blank}>Save</button>
        <button type="button" className="btn" onClick={close}>Cancel</button>
      </div>
    </form>
  );
}
