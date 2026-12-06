import { api } from "./api";
import type { Speaker } from "./bindings";
import { useState } from "react";
import { initials, tone } from "./text";

/** Names and merges a meeting's speakers. Names stay in this meeting. */
export function SpeakersPanel({ speakers, run }: { speakers: readonly Speaker[]; run: (request: Promise<unknown>) => void }) {
  return (
    <div className="speakers-view">
      <p>Names stay in this meeting. Merge two speakers if one person was split in two.</p>
      <ul className="speaker-list">
        {speakers.map((speaker) => (
          <li key={speaker.id}>
            <span className={`av ${tone({ kind: "remote", speaker: speaker.id }, speakers)}`} aria-hidden="true">
              {initials(speaker.name)}
            </span>
            <SpeakerNameField key={speaker.givenName} speaker={speaker} run={run} />
            {speakers.length > 1 && (
              <select aria-label={`Merge ${speaker.name} into`} value=""
                onChange={({ currentTarget }) => run(api.mergeSpeakers(speaker.id, Number(currentTarget.value)))}>
                <option value="" disabled>Merge into…</option>
                {speakers.filter(({ id }) => id !== speaker.id).map(({ id, name }) => (
                  <option key={id} value={id}>{name}</option>
                ))}
              </select>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

function SpeakerNameField({ speaker, run }: { speaker: Speaker; run: (request: Promise<unknown>) => void }) {
  const saved = speaker.givenName ?? "";
  const [text, setText] = useState(saved);
  function save() {
    if (text.trim() !== saved) run(api.renameSpeaker(speaker.id, text));
  }
  return (
    <form onSubmit={(event) => { event.preventDefault(); save(); }}>
      <input aria-label={`Name of ${speaker.name}`} placeholder={speaker.name} value={text}
        onChange={({ currentTarget }) => setText(currentTarget.value)} onBlur={save} />
    </form>
  );
}
