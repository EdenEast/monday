import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Plus, X } from "lucide-react";
import { useId, useState } from "react";
import { api } from "./api";
import type { MeetingItem, Tag } from "./bindings";

/** Whether a meeting has a tag. Tags differ only by more than case, as in the store. */
export function hasTag(meeting: MeetingItem, tag: string) {
  return meeting.tags.some((own) => own.toLowerCase() === tag.toLowerCase());
}

/** The tags it could be given: those in use that it lacks. */
function otherTags(meeting: MeetingItem, tags: readonly Tag[]) {
  return tags.filter(({ name }) => !hasTag(meeting, name));
}

/** A meeting's tags, each with a remove button, and a field to add one. */
export function TagEditor({ meeting, tags, run }: {
  meeting: MeetingItem;
  /** Every tag in use, offered as suggestions. */
  tags: readonly Tag[];
  run: (request: Promise<unknown>) => void;
}) {
  const [adding, setAdding] = useState(false);
  return (
    <div className="tag-row" role="group" aria-label="Tags">
      {meeting.tags.map((tag) => (
        <span key={tag} className="tag-chip tag-inline">
          #{tag}
          <button type="button" className="tag-remove" aria-label={`Remove tag ${tag}`} title="Remove tag"
            onClick={() => run(api.untagMeeting(meeting.id, tag))}>
            <X size={11} aria-hidden="true" />
          </button>
        </span>
      ))}
      {adding ? (
        <TagField suggestions={otherTags(meeting, tags)} close={() => setAdding(false)}
          add={(tag) => run(api.tagMeeting(meeting.id, tag))} />
      ) : (
        <button type="button" className="tag-add" onClick={() => setAdding(true)}>
          <Plus size={12} aria-hidden="true" /> {meeting.tags.length ? "Tag" : "Add tag"}
        </button>
      )}
    </div>
  );
}

/** A field for one tag's name, suggesting tags in use. Enter adds it and keeps the field for another. */
function TagField({ suggestions, add, close }: {
  suggestions: readonly Tag[];
  add: (tag: string) => void;
  close: () => void;
}) {
  const [text, setText] = useState("");
  const listId = useId();
  return (
    <form className="tag-form" onSubmit={(event) => {
      event.preventDefault();
      if (text.trim()) add(text.trim());
      setText("");
    }}>
      <input className="tag-field" aria-label="New tag" autoFocus list={listId} value={text}
        placeholder="Project or client" onChange={({ currentTarget }) => setText(currentTarget.value)}
        onKeyDown={({ key }) => { if (key === "Escape") close(); }}
        onBlur={() => { if (!text.trim()) close(); }} />
      <datalist id={listId}>
        {suggestions.map(({ name }) => <option key={name} value={name} />)}
      </datalist>
    </form>
  );
}

/** Asks for a new tag's name for a meeting, from the meeting list. */
export function NewTagDialog({ meeting, tags, close, run }: {
  /** The meeting to tag. `undefined` closes the dialog. */
  meeting: MeetingItem | undefined;
  tags: readonly Tag[];
  close: () => void;
  run: (request: Promise<unknown>) => void;
}) {
  const [text, setText] = useState("");
  const listId = useId();
  return (
    <Dialog open={meeting !== undefined} onOpenChange={(open) => { if (!open) { close(); setText(""); } }}>
      <DialogBackdrop className="backdrop" />
      <DialogContent className="dialog small" data-agent-hidden="">
        <DialogTitle>Tag “{meeting?.title}”</DialogTitle>
        <form onSubmit={(event) => {
          event.preventDefault();
          if (meeting && text.trim()) run(api.tagMeeting(meeting.id, text.trim()));
          setText("");
          close();
        }}>
          <input className="tag-field wide" aria-label="Tag name" autoFocus list={listId} value={text}
            placeholder="Project or client" onChange={({ currentTarget }) => setText(currentTarget.value)} />
          <datalist id={listId}>
            {meeting && otherTags(meeting, tags).map(({ name }) => <option key={name} value={name} />)}
          </datalist>
          <div className="dialog-actions">
            <DialogClose className="btn">Cancel</DialogClose>
            <button type="submit" className="btn primary" disabled={!text.trim()}>Add tag</button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}
