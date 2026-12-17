import { ChevronDown, ChevronUp, Pause, Play } from "lucide-react";
import { useMemo, useState, type CSSProperties } from "react";
import { api } from "./api";
import type { Playhead, Speaker } from "./bindings";
import { usePlayhead } from "./PlayerBar";
import { clock, shortClock, speakerColorById } from "./text";
import type { Line } from "./TranscriptLine";

const exactly = (at: number) => at;

/** Estimates talk time in whole minutes for each remote speaker from transcript lines. */
function talkMinutes(lines: readonly Line[], endMs: number): ReadonlyMap<number, number> {
  const totals = new Map<number, number>();
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.voice.kind !== "remote" || line.voice.speaker === null) continue;
    const nextAt = i + 1 < lines.length ? lines[i + 1].at : endMs;
    const span = Math.max(2000, Math.min(60_000, nextAt - line.at));
    totals.set(line.voice.speaker, (totals.get(line.voice.speaker) ?? 0) + span);
  }
  const mins = new Map<number, number>();
  for (const [id, ms] of totals) {
    mins.set(id, Math.max(1, Math.round(ms / 60_000)));
  }
  return mins;
}

type JustNamed = { id: number; label: string; name: string };

/** Finds a label in People: how many meetings have it, and how to open them. */
export type PersonLink = (name: string) => { meetings: number; open: () => void } | undefined;

/**
 * Ledger Speakers panel: one section per speaker with a 3px colour rule,
 * unnamed speakers open on paper first, named speakers collapsed below.
 */
export function SpeakersPanel({
  speakers, lines, end, lineById, meeting, playhead, meetingPlayerVisible, hidden, embedded, personLink, openSource, run,
}: {
  speakers: readonly Speaker[];
  lines: readonly Line[];
  end: number;
  lineById: ReadonlyMap<number, Line>;
  meeting: number;
  playhead: Playhead | null;
  /** True when the meeting player is on screen; example play buttons stay outlined so only one control is filled. */
  meetingPlayerVisible: boolean;
  hidden: boolean;
  /** True when rendered inside the unified desktop right-panel dock (which supplies its own border, width, and tab bar). */
  embedded?: boolean;
  /** Links a named speaker to their meetings in People. Desktop only. */
  personLink?: PersonLink;
  openSource: (segment: number, speakerId: number) => void;
  run: (request: Promise<unknown>) => void;
}) {
  const [justNamed, setJustNamed] = useState<JustNamed[]>([]);
  const minutesById = useMemo(() => talkMinutes(lines, end), [lines, end]);
  const liveAt = usePlayhead(playhead?.example ? playhead : null, exactly) ?? playhead?.at ?? 0;

  const justNamedIds = useMemo(() => new Set(justNamed.map((n) => n.id)), [justNamed]);
  const unnamedCount = speakers.filter((s) => s.givenName === null).length;

  // Fixed order: unnamed (and just-named in this session) first, then named in first-spoken order.
  const ordered = useMemo(() => {
    const top: Speaker[] = [];
    const rest: Speaker[] = [];
    for (const s of speakers) {
      if (s.givenName === null || justNamedIds.has(s.id)) top.push(s);
      else rest.push(s);
    }
    return [...top, ...rest];
  }, [speakers, justNamedIds]);

  const totalPeople = speakers.length + (lines.some((l) => l.voice.kind === "me") ? 1 : 0);

  const cls = [
    "side",
    "spks",
    meetingPlayerVisible ? "with-player" : "",
    embedded ? "embedded" : "",
  ].filter(Boolean).join(" ");

  return (
    <aside className={cls} aria-label="Speakers" hidden={hidden}>
      <div className={embedded ? "nh compact" : "nh"}>
        {!embedded && <h2>Speakers</h2>}
        <span className="muted">
          {totalPeople} {totalPeople === 1 ? "person" : "people"}
          {unnamedCount > 0 && ` · ${unnamedCount} to name`}
        </span>
      </div>

      {ordered.map((speaker) => {
        const namedNotice = justNamed.find((n) => n.id === speaker.id);
        return (
          <SpeakerSection
            key={speaker.id}
            speaker={speaker}
            speakers={speakers}
            minutes={minutesById.get(speaker.id)}
            colorVar={speakerColorById(speaker.id, speakers)}
            lineById={lineById}
            meeting={meeting}
            playhead={playhead}
            liveAt={liveAt}
            namedNotice={namedNotice}
            onNamed={(name) => setJustNamed((prev) => [...prev.filter((x) => x.id !== speaker.id), { id: speaker.id, label: speaker.label, name }])}
            person={speaker.givenName !== null ? personLink?.(speaker.givenName) : undefined}
            onUndoNamed={() => {
              setJustNamed((prev) => prev.filter((x) => x.id !== speaker.id));
              run(api.renameSpeaker(speaker.id, ""));
            }}
            openSource={(segment) => openSource(segment, speaker.id)}
            run={run}
          />
        );
      })}
    </aside>
  );
}

function SpeakerSection({
  speaker, speakers, minutes, colorVar, lineById, meeting, playhead, liveAt, namedNotice, onNamed, onUndoNamed, person, openSource, run,
}: {
  speaker: Speaker;
  speakers: readonly Speaker[];
  minutes: number | undefined;
  colorVar: string;
  lineById: ReadonlyMap<number, Line>;
  meeting: number;
  playhead: Playhead | null;
  liveAt: number;
  namedNotice: JustNamed | undefined;
  onNamed: (name: string) => void;
  onUndoNamed: () => void;
  person: ReturnType<PersonLink>;
  openSource: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
}) {
  const isUnnamed = speaker.givenName === null;
  const [expanded, setExpanded] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [merging, setMerging] = useState(false);
  const [draft, setDraft] = useState(speaker.givenName ?? "");
  const [shownCount, setShownCount] = useState(3);

  const preview = playhead?.example?.speaker === speaker.id ? playhead.example : null;
  const examples = speaker.examples;
  const visibleExamples = examples.slice(0, shownCount);
  const moreCount = Math.min(3, examples.length - visibleExamples.length);
  const others = speakers.filter((s) => s.id !== speaker.id);
  const minLabel = minutes !== undefined ? `${minutes} min` : "";

  function submitName() {
    const trimmed = draft.trim();
    if (!trimmed) return;
    run(api.renameSpeaker(speaker.id, trimmed));
    if (isUnnamed) onNamed(trimmed);
    setRenaming(false);
  }

  function mergeInto(targetId: number) {
    setMerging(false);
    run((preview ? api.backToMeeting() : Promise.resolve()).then(() => api.mergeSpeakers(speaker.id, targetId)));
  }

  const exampleList = (
    <>
      {visibleExamples.length > 0 ? visibleExamples.map((sample) => {
        const isThis = preview?.clip.segment === sample.segment;
        const isPlaying = isThis && (playhead?.playing ?? false);
        const clipLen = Math.max(1000, sample.end - sample.at);
        const elapsed = isThis ? Math.max(0, Math.min(clipLen, liveAt - sample.at)) : 0;
        const pct = isThis ? Math.min(100, (elapsed / clipLen) * 100) : 0;
        const quote = lineById.get(sample.segment)?.text;

        return (
          <div key={sample.segment} className={isThis ? "ex on" : "ex"}>
            <button
              type="button"
              className="ex-play"
              aria-label={`${isPlaying ? "Pause" : "Play"} example of ${speaker.name}`}
              title={`${isPlaying ? "Pause" : "Play"} this example`}
              onClick={() => run(isThis
                ? (playhead?.playing ? api.pausePlayback() : api.resumePlayback())
                : api.playExample(meeting, sample.segment))}
            >
              {isPlaying
                ? <Pause size={15} fill="currentColor" aria-hidden="true" />
                : <Play size={15} fill="currentColor" style={{ marginLeft: 1 }} aria-hidden="true" />}
            </button>
            <div className="ex-body">
              {quote && <div className="ex-q">“{quote}”</div>}
              {isThis && <i className="ex-bar"><b style={{ width: `${pct.toFixed(1)}%` }} /></i>}
              <div className="ex-meta">
                {isThis && (
                  <span className="ex-pl">
                    {isPlaying ? "Playing" : "Paused"} {shortClock(elapsed)} of {shortClock(clipLen)}
                  </span>
                )}
                <button
                  type="button"
                  className="link-btn ex-go"
                  aria-label={`Show example of ${speaker.name} in transcript at ${clock(sample.at)}`}
                  onClick={() => openSource(sample.segment)}
                >
                  {clock(sample.at)} · Show in transcript
                </button>
              </div>
            </div>
          </div>
        );
      }) : (
        <p className="muted ex-empty">No audio example available.</p>
      )}
    </>
  );

  // Unnamed speaker: always open on paper surface.
  if (isUnnamed) {
    return (
      <section className="who" style={{ "--c": colorVar } as CSSProperties}>
        <div className="whd">
          <strong>{speaker.label}</strong>
          {minLabel && <span className="muted">{minLabel}</span>}
        </div>
        <label className="who-lbl" htmlFor={`speaker-name-${speaker.id}`}>Who is this?</label>
        <form className="ask" onSubmit={(e) => { e.preventDefault(); submitName(); }}>
          <input
            id={`speaker-name-${speaker.id}`}
            className="who-field"
            aria-label={`Name of ${speaker.label}`}
            placeholder="Add a name"
            value={draft}
            onChange={(e) => setDraft(e.currentTarget.value)}
          />
          <button type="submit" className="btn primary" disabled={!draft.trim()}>Done</button>
        </form>
        {others.length > 0 && (
          merging ? (
            <label className="merge-row">
              <span>Same person as</span>
              <select aria-label={`Merge ${speaker.name} into`} defaultValue=""
                onChange={(e) => { if (e.currentTarget.value) mergeInto(Number(e.currentTarget.value)); }}>
                <option value="" disabled>Choose speaker…</option>
                {others.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
              </select>
              <button type="button" className="link-btn" onClick={() => setMerging(false)}>Cancel</button>
            </label>
          ) : (
            <button type="button" className="link-btn merge-link" onClick={() => setMerging(true)}>
              Same person as…
            </button>
          )
        )}
        <div className="exh">Examples</div>
        {exampleList}
        {moreCount > 0 && (
          <button type="button" className="link-btn more-link" onClick={() => setShownCount((n) => n + 3)}>
            Show {moreCount} more {moreCount === 1 ? "example" : "examples"}
          </button>
        )}
      </section>
    );
  }

  // Named speaker: collapsed by default; whole header toggles open.
  return (
    <section
      className={namedNotice ? (expanded ? "sk named open" : "sk named") : (expanded ? "sk open" : "sk")}
      style={{ "--c": colorVar } as CSSProperties}
    >
      <button
        type="button"
        className="skh"
        aria-expanded={expanded}
        aria-label={`Examples for ${speaker.name}`}
        onClick={() => setExpanded((v) => !v)}
      >
        <strong>{speaker.name}</strong>
        {minLabel && <span className="muted">{minLabel}</span>}
        <span className="chev" aria-hidden="true">
          {expanded ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
        </span>
      </button>

      {namedNotice && (
        <div className="nmd">
          {namedNotice.label} is now {namedNotice.name}.{" "}
          <button type="button" className="link-btn" onClick={onUndoNamed}>Undo</button>
        </div>
      )}

      {expanded && (
        <div className="sk-body">
          {renaming && (
            <form className="ask" onSubmit={(e) => { e.preventDefault(); submitName(); }}>
              <input
                className="who-field"
                aria-label={`Name of ${speaker.label}`}
                autoFocus
                value={draft}
                onChange={(e) => setDraft(e.currentTarget.value)}
                onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); setRenaming(false); } }}
              />
              <button type="submit" className="btn primary" disabled={!draft.trim()}>Save</button>
            </form>
          )}
          {exampleList}
          <div className="exf">
            {moreCount > 0 ? (
              <button type="button" className="link-btn" onClick={() => setShownCount((n) => n + 3)}>
                Show {moreCount} more {moreCount === 1 ? "example" : "examples"}
              </button>
            ) : <span />}
            <div className="exf-right">
              {others.length > 0 && !merging && (
                <button type="button" className="link-btn" onClick={() => setMerging(true)}>Merge</button>
              )}
              {!renaming && (
                <button type="button" className="link-btn" onClick={() => { setDraft(speaker.givenName ?? ""); setRenaming(true); }}>
                  Rename
                </button>
              )}
            </div>
          </div>
          {merging && others.length > 0 && (
            <label className="merge-row">
              <span>Same person as</span>
              <select aria-label={`Merge ${speaker.name} into`} defaultValue=""
                onChange={(e) => { if (e.currentTarget.value) mergeInto(Number(e.currentTarget.value)); }}>
                <option value="" disabled>Choose speaker…</option>
                {others.map((o) => <option key={o.id} value={o.id}>{o.name}</option>)}
              </select>
              <button type="button" className="link-btn" onClick={() => setMerging(false)}>Cancel</button>
            </label>
          )}
          {person && (
            <button type="button" className="link-btn person-link" onClick={person.open}>
              Meetings labelled {speaker.name} ({person.meetings})
            </button>
          )}
        </div>
      )}
    </section>
  );
}
