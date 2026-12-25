import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { Annotation, Compartment, EditorSelection, EditorState, Transaction } from "@codemirror/state";
import { EditorView, keymap, placeholder as cmPlaceholder } from "@codemirror/view";
import { Bold, Code2, Heading2, List, ListTodo, Pencil } from "lucide-react";
import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import {
  checkboxToggle,
  livePreviewExtension,
  markdownLanguage,
  mentionPeopleFacet,
  personMentionCompletion,
  sourceModeExtension,
  type MentionPerson,
} from "./livePreview";
import { leaveNotes, storeNotes, typedNotes, typeNotes } from "./myNotes";

const growsItself = CSS.supports("field-sizing", "content");

/** Grows with its text, where the browser does not do that itself. */
export function fit(box: HTMLTextAreaElement) {
  if (growsItself) return;
  box.style.height = "auto";
  box.style.height = `${box.scrollHeight}px`;
}

export interface NoteBoxHandle {
  focus: (options?: { toEndIfStart?: boolean }) => void;
  blur: () => void;
  getValue: () => string;
  setValue: (text: string) => void;
  isFocused: () => boolean;
}

const sourceModeKey = "monday.notes.sourceMode";
const sourceModeListeners = new Set<(on: boolean) => void>();

function readSourceMode(): boolean {
  try {
    return localStorage.getItem(sourceModeKey) === "true";
  } catch {
    return false;
  }
}

function writeSourceMode(on: boolean) {
  try {
    localStorage.setItem(sourceModeKey, String(on));
  } catch {
    // Preference stays in memory for this session.
  }
  for (const listener of sourceModeListeners) listener(on);
}

/** Shared Source Mode preference for the Markdown note editor. Defaults to Live Preview (`false`). */
export function useSourceMode(): [boolean, () => void] {
  const [sourceMode, setSourceMode] = useState(readSourceMode);
  useEffect(() => {
    sourceModeListeners.add(setSourceMode);
    return () => { sourceModeListeners.delete(setSourceMode); };
  }, []);
  return [sourceMode, () => writeSourceMode(!sourceMode)];
}

export function SourceModeToggle({ sourceMode, toggle }: { sourceMode: boolean; toggle: () => void }) {
  return (
    <button
      type="button"
      className="btn ghost sm my-notes-mode"
      aria-pressed={sourceMode}
      title={sourceMode ? "Switch to live preview" : "Switch to source mode"}
      onClick={toggle}
    >
      <Code2 size={14} aria-hidden="true" />
      Markdown source
    </button>
  );
}

const externalLoad = Annotation.define<boolean>();
const lineMarks = /^(?:#{1,6} |- \[[ xX]\] |- )/;

/** Puts `mark` at the start of the cursor's line, or takes it away, inside CodeMirror's undo history. */
function markLine(view: EditorView, mark: string) {
  const head = view.state.selection.main.head;
  const line = view.state.doc.lineAt(head);
  const old = line.text.match(lineMarks)?.[0] ?? "";
  const next = old === mark ? "" : mark;
  const back = Math.max(line.from + next.length, head + next.length - old.length);
  view.dispatch({
    changes: { from: line.from, to: line.from + old.length, insert: next },
    selection: EditorSelection.cursor(back),
  });
}

function wrapInline(view: EditorView, delimiter: string) {
  const { from, to } = view.state.selection.main;
  const selected = view.state.doc.sliceString(from, to);
  view.dispatch({
    changes: { from, to, insert: `${delimiter}${selected}${delimiter}` },
    selection: EditorSelection.range(from + delimiter.length, to + delimiter.length),
  });
}

/**
 * Obsidian-style Markdown note editor: renders Live Preview by default, reveals
 * raw Markdown syntax when the cursor is on an item, and toggles to Source Mode.
 */
export function NoteBox({ box, label, placeholder, initial, sourceMode = false, people = [], onText, onLeave }: {
  box: RefObject<NoteBoxHandle | null>;
  label: string;
  placeholder: string;
  initial: string;
  sourceMode?: boolean;
  people?: readonly MentionPerson[];
  onText: (text: string) => void;
  onLeave?: () => void;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const modeCompartment = useRef(new Compartment());
  const peopleCompartment = useRef(new Compartment());
  const onTextRef = useRef(onText);
  const onLeaveRef = useRef(onLeave);
  onTextRef.current = onText;
  onLeaveRef.current = onLeave;

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return;

    const state = EditorState.create({
      doc: initial,
      extensions: [
        history(),
        personMentionCompletion,
        keymap.of([
          { key: "Mod-b", run: (v) => { wrapInline(v, "**"); return true; } },
          { key: "Mod-i", run: (v) => { wrapInline(v, "*"); return true; } },
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        markdownLanguage,
        peopleCompartment.current.of(mentionPeopleFacet.of(people)),
        modeCompartment.current.of(sourceMode ? sourceModeExtension : livePreviewExtension),
        cmPlaceholder(placeholder),
        EditorView.lineWrapping,
        EditorView.contentAttributes.of({
          "aria-label": label,
          spellcheck: "true",
        }),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          if (update.transactions.every((tr) => tr.annotation(externalLoad))) return;
          onTextRef.current(update.state.doc.toString());
          if (!update.view.hasFocus && update.transactions.some((tr) => tr.annotation(checkboxToggle))) {
            onLeaveRef.current?.();
          }
        }),
        EditorView.domEventHandlers({
          blur() {
            onLeaveRef.current?.();
          },
        }),
      ],
    });

    const view = new EditorView({ state, parent: host });
    viewRef.current = view;
    return () => {
      viewRef.current = null;
      view.destroy();
    };
    // Initial document and static labels only; external doc/mode updates flow through effects.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [label, placeholder]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: modeCompartment.current.reconfigure(sourceMode ? sourceModeExtension : livePreviewExtension),
    });
  }, [sourceMode]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: peopleCompartment.current.reconfigure(mentionPeopleFacet.of(people)),
    });
  }, [people]);

  useImperativeHandle(box, () => ({
    focus(options) {
      const view = viewRef.current;
      if (!view) return;
      view.focus();
      if (options?.toEndIfStart && view.state.selection.main.to === 0) {
        const end = view.state.doc.length;
        view.dispatch({ selection: EditorSelection.cursor(end) });
      }
    },
    blur() {
      viewRef.current?.contentDOM.blur();
    },
    getValue() {
      return viewRef.current?.state.doc.toString() ?? "";
    },
    setValue(text: string) {
      const view = viewRef.current;
      if (!view) return;
      const current = view.state.doc.toString();
      if (current === text) return;
      view.dispatch({
        changes: { from: 0, to: current.length, insert: text },
        annotations: [externalLoad.of(true), Transaction.addToHistory.of(false)],
      });
    },
    isFocused() {
      return viewRef.current?.hasFocus ?? false;
    },
  }), []);

  return (
    <div className="note-edit">
      <div ref={hostRef} className="note-box" />
      <FormatBar viewRef={viewRef} />
    </div>
  );
}

/** The person's own notes on a meeting, stored as they type. `action` sits beside their heading. */
export function MyNotes({ meeting, saved, people, action }: {
  meeting: number;
  saved: string;
  people?: readonly MentionPerson[];
  action?: (box: RefObject<NoteBoxHandle | null>) => ReactNode;
}) {
  const box = useRef<NoteBoxHandle>(null);
  const timer = useRef<number>(undefined);
  const [problem, setProblem] = useState<string>();
  const [sourceMode, toggleSourceMode] = useSourceMode();

  const save = (how: (meeting: number) => Promise<void>) => {
    window.clearTimeout(timer.current);
    how(meeting).then(() => setProblem(undefined), (error: unknown) =>
      setProblem(error instanceof Error ? error.message : String(error)));
  };
  const store = () => save(storeNotes);
  const leave = () => save(leaveNotes);

  // Loaded text is taken only until someone types here.
  useLayoutEffect(() => {
    if (!box.current || typedNotes(meeting) !== undefined || box.current.getValue() === saved) return;
    box.current.setValue(saved);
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
    // Focusable, so "Jump to My notes" lands here.
    <section className="my-notes" tabIndex={-1}>
      <div className="my-notes-head">
        <h2>My notes</h2>
        <button type="button" className="btn ghost sm my-notes-edit" onClick={() => box.current?.focus()}>
          <Pencil size={14} aria-hidden="true" /> Edit notes
        </button>
        <SourceModeToggle sourceMode={sourceMode} toggle={toggleSourceMode} />
        {action?.(box)}
      </div>
      <NoteBox box={box} label="My notes" placeholder="Write a note…" initial={typedNotes(meeting) ?? saved}
        sourceMode={sourceMode} people={people}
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

/** Formatting buttons above a phone's keyboard, in place of the modes. Hidden until the box has focus. */
function FormatBar({ viewRef }: { viewRef: RefObject<EditorView | null> }) {
  const act = (change: (view: EditorView) => void) => () => { if (viewRef.current) change(viewRef.current); };
  return (
    // Keeps focus, and so the keyboard, in the text box.
    <div className="format-bar" role="toolbar" aria-label="Formatting" onPointerDown={(event) => event.preventDefault()}>
      <button type="button" onClick={act((v) => markLine(v, "## "))}><Heading2 size={18} aria-hidden="true" />Heading</button>
      <button type="button" onClick={act((v) => markLine(v, "- "))}><List size={18} aria-hidden="true" />List</button>
      <button type="button" onClick={act((v) => markLine(v, "- [ ] "))}><ListTodo size={18} aria-hidden="true" />Task</button>
      <button type="button" onClick={act((v) => wrapInline(v, "**"))}><Bold size={18} aria-hidden="true" />Bold</button>
      <button type="button" className="done" onClick={act((v) => v.contentDOM.blur())}>Done</button>
    </div>
  );
}
