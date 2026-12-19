import { Bold, Heading2, List, ListTodo, Pencil } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { leaveNotes, storeNotes, typedNotes, typeNotes } from "./myNotes";

const growsItself = CSS.supports("field-sizing", "content");

/** Grows with its text, where the browser does not do that itself. */
export function fit(box: HTMLTextAreaElement) {
  if (growsItself) return;
  box.style.height = "auto";
  box.style.height = `${box.scrollHeight}px`;
}

/**
 * A text box for notes. The browser keeps the text, not React, so nothing
 * Monday does while someone types can move the cursor or clear undo.
 */
export function NoteBox({ box, label, placeholder, initial, onText, onLeave }: {
  box: RefObject<HTMLTextAreaElement | null>;
  label: string;
  placeholder: string;
  initial: string;
  onText: (text: string) => void;
  onLeave?: () => void;
}) {
  useLayoutEffect(() => { if (box.current) fit(box.current); }, [box]);
  return (
    <div className="note-edit">
      <textarea ref={box} className="note-box" aria-label={label} placeholder={placeholder} defaultValue={initial} rows={3}
        onInput={({ currentTarget }) => { fit(currentTarget); onText(currentTarget.value); }} onBlur={onLeave} />
      <FormatBar box={box} />
    </div>
  );
}

/** The person's own notes on a meeting, stored as they type. `action` sits beside their heading. */
export function MyNotes({ meeting, saved, action }: {
  meeting: number;
  saved: string;
  action?: (box: RefObject<HTMLTextAreaElement | null>) => ReactNode;
}) {
  const box = useRef<HTMLTextAreaElement>(null);
  const timer = useRef<number>(undefined);
  const [problem, setProblem] = useState<string>();

  const save = (how: (meeting: number) => Promise<void>) => {
    window.clearTimeout(timer.current);
    how(meeting).then(() => setProblem(undefined), (error: unknown) =>
      setProblem(error instanceof Error ? error.message : String(error)));
  };
  const store = () => save(storeNotes);
  const leave = () => save(leaveNotes);

  // Loaded text is taken only until someone types here.
  useLayoutEffect(() => {
    if (!box.current || typedNotes(meeting) !== undefined || box.current.value === saved) return;
    box.current.value = saved;
    fit(box.current);
  }, [meeting, saved]);

  useEffect(() => {
    const leaving = () => { if (document.visibilityState === "hidden") leave(); };
    document.addEventListener("visibilitychange", leaving);
    window.addEventListener("pagehide", leave);
    return () => {
      document.removeEventListener("visibilitychange", leaving);
      window.removeEventListener("pagehide", leave);
      leave();
    };
  }, [meeting]);

  return (
    <section className="my-notes">
      <div className="my-notes-head">
        <h2>My notes</h2>
        <button type="button" className="icon-btn my-notes-edit" aria-label="Edit notes" title="Edit notes"
          onClick={() => box.current?.focus()}>
          <Pencil size={15} aria-hidden="true" />
        </button>
        {action?.(box)}
      </div>
      <NoteBox box={box} label="My notes" placeholder="Write a note…" initial={typedNotes(meeting) ?? saved}
        onText={(text) => {
          typeNotes(meeting, text);
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(store, 600);
        }}
        onLeave={leave} />
      {problem !== undefined && (
        <p className="notes-error" role="alert">
          Your notes are not saved yet. {problem}{" "}
          <button type="button" className="link-btn" onClick={store}>Try again</button>
        </p>
      )}
    </section>
  );
}

const lineMarks = /^(?:#{1,6} |- \[[ x]\] |- )/;

/** Puts `mark` at the start of the cursor's line, or takes it away. Typed through the browser, so undo works. */
function markLine(box: HTMLTextAreaElement, mark: string) {
  const { value, selectionStart: at } = box;
  const start = value.lastIndexOf("\n", at - 1) + 1;
  const old = value.slice(start).match(lineMarks)?.[0] ?? "";
  const next = old === mark ? "" : mark;
  box.setSelectionRange(start, start + old.length);
  document.execCommand(next ? "insertText" : "delete", false, next);
  const back = Math.max(start + next.length, at + next.length - old.length);
  box.setSelectionRange(back, back);
}

function bold(box: HTMLTextAreaElement) {
  const { value, selectionStart: from, selectionEnd: to } = box;
  document.execCommand("insertText", false, `**${value.slice(from, to)}**`);
  box.setSelectionRange(from + 2, to + 2);
}

/** Formatting buttons above a phone's keyboard, in place of the modes. Hidden until the box has focus. */
function FormatBar({ box }: { box: RefObject<HTMLTextAreaElement | null> }) {
  const act = (change: (box: HTMLTextAreaElement) => void) => () => { if (box.current) change(box.current); };
  return (
    // Keeps focus, and so the keyboard, in the text box.
    <div className="format-bar" role="toolbar" aria-label="Formatting" onPointerDown={(event) => event.preventDefault()}>
      <button type="button" onClick={act((b) => markLine(b, "## "))}><Heading2 size={18} aria-hidden="true" />Heading</button>
      <button type="button" onClick={act((b) => markLine(b, "- "))}><List size={18} aria-hidden="true" />List</button>
      <button type="button" onClick={act((b) => markLine(b, "- [ ] "))}><ListTodo size={18} aria-hidden="true" />Task</button>
      <button type="button" onClick={act(bold)}><Bold size={18} aria-hidden="true" />Bold</button>
      <button type="button" className="done" onClick={act((b) => b.blur())}>Done</button>
    </div>
  );
}
