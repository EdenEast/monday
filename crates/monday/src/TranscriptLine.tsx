import { Check, Flag, Pause, Play } from "lucide-react";
import { memo } from "react";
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
  play: (line: Line, heard: Heard) => void;
  move: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
};

const speakerOf = (voice: LineVoice) => (voice.kind === "remote" ? voice.speaker : null);

export const TranscriptLine = memo(function TranscriptLine(props: LineProps) {
  const { line, speakers, terms, active, found, heard, citation, canPlay, liveTail, moving, play, move, run } = props;
  const playing = heard === "playing";
  const current = speakerOf(line.voice);
  const others = speakers.filter(({ id }) => id !== current);
  const movable = line.voice.kind === "remote" && others.length > 0;
  const name = displayName(line.name);

  return (
    <article className="line" tabIndex={-1} data-segment={line.id} data-active={active}
      data-found={found} data-current={heard} aria-current={heard !== undefined || undefined}>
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
        <p>
          <Highlight text={line.text} terms={terms} />
          {liveTail && <span className="caret" aria-hidden="true" />}
        </p>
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
