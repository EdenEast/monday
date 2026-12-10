import { ChevronDown, ChevronLeft, ChevronRight, ExternalLink, Pause, Play } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";
import type { Playhead, Speaker } from "./bindings";
import { clock } from "./text";
import type { Line } from "./TranscriptLine";

/** Naming stays visible; examples and merging expand beneath each speaker. */
export function SpeakersPanel({ speakers, lineById, meeting, playhead, hidden, openSource, run }: {
  speakers: readonly Speaker[];
  lineById: ReadonlyMap<number, Line>;
  meeting: number;
  playhead: Playhead | null;
  hidden: boolean;
  openSource: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
}) {
  return (
    <div className="speakers-view" hidden={hidden}>
      <p>Expand a speaker to listen to examples. Names stay in this meeting.</p>
      <ul className="speaker-list">
        {speakers.map(speaker => <SpeakerCard key={speaker.id} speaker={speaker} speakers={speakers}
          lineById={lineById} meeting={meeting} playhead={playhead} openSource={openSource} run={run} />)}
      </ul>
    </div>
  );
}

function SpeakerCard({ speaker, speakers, lineById, meeting, playhead, openSource, run }: {
  speaker: Speaker;
  speakers: readonly Speaker[];
  lineById: ReadonlyMap<number, Line>;
  meeting: number;
  playhead: Playhead | null;
  openSource: (segment: number) => void;
  run: (request: Promise<unknown>) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [selected, setSelected] = useState<number>();
  const preview = playhead?.example?.speaker === speaker.id ? playhead.example : null;
  useEffect(() => { if (preview) setSelected(preview.clip.segment); }, [preview?.clip.segment]);
  const examples = speaker.examples;
  const index = Math.max(0, examples.findIndex(example => example.segment === selected));
  const sample = examples[index];
  const hearing = sample !== undefined && preview?.clip.segment === sample.segment;
  const region = `speaker-examples-${meeting}-${speaker.id}`;

  function cycle(by: number) {
    const next = examples[(index + by + examples.length) % examples.length];
    if (!next) return;
    setSelected(next.segment);
    if (preview) run(api.playExample(meeting, next.segment));
  }

  return (
    <li>
      <div className="speaker-heading">
        <button type="button" className="speaker-expand" aria-expanded={expanded} aria-controls={region}
          aria-label={`Examples for ${speaker.name}`} onClick={() => setExpanded(!expanded)}>
          {expanded ? <ChevronDown size={16} aria-hidden="true" /> : <ChevronRight size={16} aria-hidden="true" />}
          <span>{speaker.label}</span>
        </button>
        <SpeakerNameField key={speaker.givenName} speaker={speaker} run={run} />
      </div>
      <div id={region} className="speaker-details" hidden={!expanded}>
        {sample ? <>
          <div className="speaker-example-nav" role="group" aria-label={`Examples of ${speaker.name}`}>
            <button type="button" className="btn" aria-label={`Previous example of ${speaker.name}`} title="Previous example"
              disabled={examples.length < 2} onClick={() => cycle(-1)}><ChevronLeft size={16} aria-hidden="true" /></button>
            <span aria-live="polite">Example {index + 1} of {examples.length}</span>
            <button type="button" className="btn" aria-label={`Next example of ${speaker.name}`} title="Next example"
              disabled={examples.length < 2} onClick={() => cycle(1)}><ChevronRight size={16} aria-hidden="true" /></button>
            <span className="speaker-example-duration">{clock(sample.end - sample.at)}</span>
          </div>
          <p className="speaker-sample-text">{lineById.get(sample.segment)?.text}</p>
          <div className="speaker-example-actions">
            <button type="button" className="btn primary" aria-label={`${hearing && playhead?.playing ? "Pause" : "Play"} example of ${speaker.name}`}
              onClick={() => run(hearing ? playhead?.playing ? api.pausePlayback() : api.resumePlayback() : api.playExample(meeting, sample.segment))}>
              {hearing && playhead?.playing ? <Pause size={14} aria-hidden="true" /> : <Play size={14} aria-hidden="true" />}
              {hearing && playhead?.playing ? "Pause example" : "Play example"}
            </button>
            <button type="button" className="btn" onClick={() => openSource(sample.segment)}
              aria-label={`View example of ${speaker.name} in transcript at ${clock(sample.at)}`}>
              <ExternalLink size={14} aria-hidden="true" /> {clock(sample.at)} · View in transcript
            </button>
          </div>
        </> : <p>No audio example available.</p>}
        {speakers.length > 1 && <label className="speaker-merge">Same person as
          <select aria-label={`Merge ${speaker.name} into`} value=""
            onChange={({ currentTarget }) => {
              const into = Number(currentTarget.value);
              run((preview ? api.backToMeeting() : Promise.resolve()).then(() => api.mergeSpeakers(speaker.id, into)));
            }}>
            <option value="" disabled>Merge into…</option>
            {speakers.filter(({ id }) => id !== speaker.id).map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
          </select>
        </label>}
      </div>
    </li>
  );
}

function SpeakerNameField({ speaker, run }: { speaker: Speaker; run: (request: Promise<unknown>) => void }) {
  const saved = speaker.givenName ?? "";
  const [text, setText] = useState(saved);
  function save() {
    if (text.trim() !== saved) run(api.renameSpeaker(speaker.id, text));
  }
  return (
    <form onSubmit={event => { event.preventDefault(); save(); }}>
      <input aria-label={`Name of ${speaker.label}`} placeholder="Add a name" value={text}
        onChange={({ currentTarget }) => setText(currentTarget.value)} onBlur={save} />
    </form>
  );
}