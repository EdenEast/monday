import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogDescription, DialogTitle } from "@ui-sdk/react/dialog";
import { X } from "lucide-react";
import { useState } from "react";
import { api } from "./api";
import type { Speaker } from "./bindings";
import { initials, tone } from "./text";

type Run = (request: Promise<unknown>) => void;

export function SpeakersDialog({ open, setOpen, speakers, run }: {
  open: boolean; setOpen: (open: boolean) => void; speakers: readonly Speaker[]; run: Run;
}) {
  return <Dialog open={open} onOpenChange={setOpen}>
    <DialogBackdrop className="backdrop" />
    <DialogContent className="dialog" data-agent-hidden="">
      <DialogTitle>Speakers</DialogTitle>
      <DialogDescription>Names stay in this meeting. Merge two speakers if one person was split in two.</DialogDescription>
      <ul className="speaker-list">
        {speakers.map((speaker) => <li key={speaker.id}>
          <span className={`avatar ${tone({ kind: "remote", speaker: speaker.id }, speakers)}`} aria-hidden="true">{initials(speaker.name)}</span>
          {/* A new name from the store starts the field afresh. */}
          <NameField key={speaker.givenName} speaker={speaker} run={run} />
          {speakers.length > 1 && <select aria-label={`Merge ${speaker.name} into`} value=""
            onChange={({ currentTarget }) => run(api.mergeSpeakers(speaker.id, Number(currentTarget.value)))}>
            <option value="" disabled>Merge into…</option>
            {speakers.filter(({ id }) => id !== speaker.id).map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
          </select>}
        </li>)}
      </ul>
      <DialogClose className="dialog-close" aria-label="Close"><X size={16} /></DialogClose>
    </DialogContent>
  </Dialog>;
}

function NameField({ speaker, run }: { speaker: Speaker; run: Run }) {
  const saved = speaker.givenName ?? "";
  const [text, setText] = useState(saved);
  function save() {
    if (text.trim() !== saved) run(api.renameSpeaker(speaker.id, text));
  }
  return <form onSubmit={(event) => { event.preventDefault(); save(); }}>
    <input aria-label={`Name of ${speaker.name}`} placeholder={speaker.name} value={text}
      onChange={({ currentTarget }) => setText(currentTarget.value)} onBlur={save} />
  </form>;
}
