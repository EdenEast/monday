import { MenuTrigger } from "@ui-sdk/react/menu";
import { Bookmark, Ellipsis, Mic, Pause, X } from "lucide-react";
import { memo, useState, type CSSProperties } from "react";
import { api } from "./api";
import type { LineVoice, NoteKind, Speaker, Term, TranscriptRow } from "./bindings";
import { clock, displayName, Highlight, speakerColor, speakerNameColor } from "./text";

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

/** One marked moment in the transcript (#108). */
export function MomentMark({ id, at, active, onSelect, onDelete }: {
  id: number;
  at: number;
  active: boolean;
  onSelect: () => void;
  onDelete: () => void;
}) {
  return (
    <div className="moment-mark" data-moment={id} data-active={active || undefined} tabIndex={-1}>
      <span className="mmark">
        <button
          type="button"
          className="mmark-jump"
          aria-label={`Jump to marked moment at ${clock(at)}`}
          onClick={onSelect}
        >
          <Bookmark size={12} strokeWidth={2.2} aria-hidden="true" />
          Marked · {clock(at)}
        </button>
        <button
          type="button"
          className="mmark-del"
          aria-label={`Remove mark at ${clock(at)}`}
          title="Remove mark"
          onClick={onDelete}
        >
          <X size={12} aria-hidden="true" />
        </button>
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
  /** Ringed in the speaker's colour when opened via "Show in transcript". */
  highlighted?: boolean;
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
  /** Whether a marked moment sits at this line's start (#108). */
  marked: boolean;
  /** Toggles a marked moment at this line's start (#108). */
  toggleMoment: ((line: Line) => void) | undefined;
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
    line, speakers, terms, active, found, highlighted, heard, liveTail, moving,
    pick, picked, hasMenu, marked, toggleMoment, editing, stopEditing, play, move, run,
  } = props;
  const canPlay = props.canPlay && !pick;
  const playing = heard === "playing";
  const current = speakerOf(line.voice);
  const unknownRemote = line.voice.kind === "remote" && current === null;
  const others = speakers.filter(({ id }) => id !== current);
  const movable = !pick && line.voice.kind === "remote" && current !== null && others.length > 0;
  const name = unknownRemote ? "Others" : displayName(line.name);
  const colorVar = speakerColor(line.voice, speakers);
  const nameColor = speakerNameColor(line.voice, speakers);
  const paragraphs = line.text.split(/\n\n+/);

  return (
    <article
      className={unknownRemote ? "line unk" : liveTail ? "line part" : "line"}
      style={{ "--c": colorVar } as CSSProperties}
      tabIndex={-1}
      data-segment={line.id}
      data-active={active}
      data-found={found}
      data-highlighted={highlighted || undefined}
      data-current={heard}
      data-picked={picked || undefined}
      data-dictation={line.dictation || undefined}
      aria-current={heard !== undefined || undefined}
    >
      {pick && (
        // Covers the row, so a click anywhere on it chooses the line.
        <button type="button" className="pick-row" aria-pressed={picked}
          aria-label={`Choose the line at ${clock(line.at)}`} onClick={() => pick(line.id)} />
      )}

      <div className="line-meta">
        <span className="line-nm" style={nameColor ? { "--speaker-name": nameColor } as CSSProperties : undefined}>
          {movable ? (
            <button type="button" className="speaker-name" title="Move this line to another speaker"
              aria-expanded={moving} onClick={() => move(line.id)}>
              {name}
            </button>
          ) : name}
        </span>

        {canPlay ? (
          <button type="button" className="line-tm play" data-playing={playing} onClick={() => play(line, heard)}
            aria-label={playing ? "Pause" : heard === "paused" ? "Resume" : `Play from ${clock(line.at)}`}>
            {clock(line.at)}
          </button>
        ) : (
          <span className="line-tm">{clock(line.at)}</span>
        )}
      </div>

      <div className="line-body">
        {editing ? (
          <LineEditor line={line} close={stopEditing} save={(text) => run(api.editSegment(line.id, text))} />
        ) : (
          <div className="line-txt">
            {paragraphs.map((para, idx) => (
              <p key={idx}>
                <Highlight text={para} terms={terms} />
                {liveTail && idx === paragraphs.length - 1 && <>…<span className="caret" aria-hidden="true" /></>}
              </p>
            ))}
          </div>
        )}

        {line.dictation && (
          <div className="line-tools">
            <span className="tag dictation-tag">
              <Mic size={11} strokeWidth={2.2} aria-hidden="true" /> Dictation
            </span>
          </div>
        )}

        {moving && (
          <div className="move-to" role="group" aria-label="Move this line to">
            <span>Move to</span>
            {others.map(({ id, name: otherName }) => (
              <button key={id} type="button" className="btn" onClick={() => {
                run(api.moveSegment(line.id, id));
                move(line.id);
              }}>{otherName}</button>
            ))}
            <button type="button" className="btn ghost" onClick={() => move(line.id)}>Cancel</button>
          </div>
        )}
      </div>

      {!editing && (toggleMoment || hasMenu) && (
        <div className="line-corner">
          {toggleMoment && (
            <button
              type="button"
              className="icon-btn line-mark"
              aria-pressed={marked}
              aria-label={marked ? `Remove moment at ${clock(line.at)}` : `Mark moment at ${clock(line.at)}`}
              title={marked ? "Remove moment" : "Mark moment"}
              onClick={() => toggleMoment(line)}
            >
              <Bookmark size={15} fill={marked ? "currentColor" : "none"} aria-hidden="true" />
            </button>
          )}
          {hasMenu && (
            <MenuTrigger payload={line.id} className="icon-btn line-menu" aria-label={`Actions for the line at ${clock(line.at)}`}
              title="Edit or transcribe again">
              <Ellipsis size={16} aria-hidden="true" />
            </MenuTrigger>
          )}
        </div>
      )}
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
