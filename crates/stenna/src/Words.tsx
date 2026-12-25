import { Download, Plus, Upload, X } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { api } from "./api";
import type { HeardPreview, WordKind, WordRule } from "./bindings";
import { Confirm } from "./Confirm";
import { SettingsImportDialog, formatImportSummary, useSettingsTransfer } from "./SettingsTransfer";

/** The rule being edited: a new one of a kind, or a stored one. */
type Editing = { kind: WordKind; rule: WordRule | null; heard?: string };

/**
 * Settings → Words: fixes for words the model gets wrong, used in meetings
 * and dictation, and below them snippets, used in dictation only.
 */
export function WordsPage({ desktop = true }: { desktop?: boolean } = {}) {
  const [rules, setRules] = useState<WordRule[]>();
  const [editing, setEditing] = useState<Editing>();
  const [problem, setProblem] = useState<string>();
  const { busy, status, setStatus, problem: transferProblem, preview, setPreview, runExport, runPickImport } = useSettingsTransfer("words");
  const reload = () => api.wordRules().then(setRules, (error) => setProblem(String(error)));
  useEffect(() => { void reload(); }, []);

  const done = () => { setEditing(undefined); void reload(); };
  const remove = (rule: WordRule) => api.removeWordRule(rule.id).then(reload, (error) => setProblem(String(error)));
  const list = (kind: WordKind) => (rules ?? []).filter((rule) => rule.kind === kind);
  const section = (kind: WordKind) => (
    <RuleList kind={kind} rules={list(kind)} editing={editing} edit={setEditing} remove={remove} done={done} />
  );

  const errorText = transferProblem ?? problem;

  return (
    <>
      <div className="dbody-head">
        <div style={{ flex: 1 }}>
          <h3>Words</h3>
          <div className="sub">Custom word replacements and dictation snippets. Matches whole words and ignores capitals.</div>
        </div>
        {desktop && (
          <div className="field-ctl">
            <button type="button" className="btn ghost" disabled={busy} onClick={() => void runPickImport()}>
              <Upload size={14} aria-hidden="true" /> Import
            </button>
            <button type="button" className="btn ghost" disabled={busy} onClick={() => void runExport({
              includeSettings: false,
              includeModes: false,
              includeWordList: true,
              appearance: null,
              reading: null,
            }, "word list")}>
              <Download size={14} aria-hidden="true" /> Export
            </button>
          </div>
        )}
      </div>
      {status !== undefined && <p className="transfer-status" role="status">{status}</p>}
      {errorText !== undefined && <p className="setting-problem" role="alert">{errorText}</p>}

      <SettingsImportDialog
        preview={preview}
        scope="words"
        onClose={() => setPreview(null)}
        onImported={(result) => {
          setStatus(formatImportSummary(result));
          if (result.warnings.length > 0) setProblem(result.warnings.join(" "));
          void reload();
        }}
      />

      <div className="words-head">
        <div>
          <h4>Word fixes</h4>
          <small>Used in meetings and dictation.</small>
        </div>
        <button type="button" className="btn" onClick={() => setEditing({ kind: "fix", rule: null })}>
          <Plus size={14} aria-hidden="true" /> Add word
        </button>
      </div>
      {section("fix")}

      <div className="words-head">
        <div>
          <h4>Snippets</h4>
          <small>Turn a phrase into longer text, such as your address. Dictation only, so a snippet never puts your text into a meeting.</small>
        </div>
        <button type="button" className="btn" onClick={() => setEditing({ kind: "snippet", rule: null })}>
          <Plus size={14} aria-hidden="true" /> Add snippet
        </button>
      </div>
      {section("snippet")}
    </>
  );
}

function RuleList({ kind, rules, editing, edit, remove, done }: {
  kind: WordKind;
  rules: WordRule[];
  editing: Editing | undefined;
  edit: (editing: Editing) => void;
  remove: (rule: WordRule) => void;
  done: () => void;
}) {
  const [removing, setRemoving] = useState<WordRule>();
  const adding = editing?.kind === kind && editing.rule === null;
  const editor = (rule: WordRule | null) => (
    <RuleEditor kind={kind} rule={rule} heard={editing?.heard} close={done} />
  );
  if (rules.length === 0 && !adding) {
    return (
      <p className="words-empty">
        {kind === "fix"
          ? "No words yet. Add one when the model gets a name wrong, such as “cube ernetes” for Kubernetes."
          : "No snippets yet. Start each with “insert”, such as “insert my address”, so it never fires by chance."}
      </p>
    );
  }
  return (
    <div className="words-table" role="table" aria-label={kind === "fix" ? "Word fixes" : "Snippets"}>
      <div className="words-row words-th" role="row">
        <span role="columnheader">When Stenna hears</span>
        <span aria-hidden="true" />
        <span role="columnheader">It writes</span>
        <span />
      </div>
      {adding && editor(null)}
      {rules.map((rule) => editing?.rule?.id === rule.id ? <div key={rule.id}>{editor(rule)}</div> : (
        <div key={rule.id} className="words-row" role="row">
          <span role="cell" className="heard">{rule.heard.map((h) => <span key={h} className="chip">{h}</span>)}</span>
          <span aria-hidden="true" className="arrow">→</span>
          <span role="cell" className={kind === "snippet" ? "write long" : "write"}>{rule.write}</span>
          <span role="cell" className="acts">
            <button type="button" className="btn ghost sm" aria-label={`Edit ${firstLine(rule.write)}`}
              onClick={() => edit({ kind, rule })}>
              Edit
            </button>
            <button type="button" className="btn sm remove" aria-label={`Remove ${firstLine(rule.write)}`}
              onClick={() => setRemoving(rule)}>
              Remove
            </button>
          </span>
        </div>
      ))}
      <Confirm open={removing !== undefined} setOpen={(open) => { if (!open) setRemoving(undefined); }}
        title={`Remove “${firstLine(removing?.write ?? "")}”?`} action="Remove"
        confirm={() => { if (removing) remove(removing); }}>
        {kind === "fix"
          ? "Past meetings go back to what the model wrote."
          : "Dictation stops expanding it."}
      </Confirm>
    </div>
  );
}

/** Adds or edits one rule, in place in its list. */
function RuleEditor({ kind, rule, heard: start, close }: {
  kind: WordKind;
  rule: WordRule | null;
  /** A phrase to start a new rule with. */
  heard?: string;
  close: () => void;
}) {
  const [heard, setHeard] = useState<string[]>(rule?.heard ?? (start ? [start] : []));
  const [typing, setTyping] = useState("");
  const [write, setWrite] = useState(rule?.write ?? "");
  const [fixPast, setFixPast] = useState(true);
  const [problem, setProblem] = useState<string>();
  const [removing, setRemoving] = useState(false);
  const preview = usePreview(kind === "fix" ? [...heard, typing].filter((h) => h.trim()) : []);
  const typed = useRef<HTMLInputElement>(null);
  const id = useId();

  const phrases = () => [...heard, typing].map((h) => h.trim()).filter(Boolean);
  const addTyped = () => {
    const phrase = typing.trim();
    if (phrase && !heard.includes(phrase)) setHeard([...heard, phrase]);
    setTyping("");
  };
  async function save() {
    try {
      await api.saveWordRule(rule?.id ?? null, kind, phrases(), write, kind === "fix" && fixPast);
      close();
    } catch (error) {
      setProblem(String(error));
    }
  }
  async function remove() {
    if (rule === null) return;
    try {
      await api.removeWordRule(rule.id);
      close();
    } catch (error) {
      setProblem(String(error));
    }
  }

  const common = phrases().find(isEveryday);
  const label = kind === "fix" ? "word" : "snippet";

  return (
    <form className="word-editor" aria-label={rule ? `Edit ${label}` : `Add ${label}`}
      onSubmit={(event) => { event.preventDefault(); void save(); }}>
      <div className="word-field" role="group" aria-labelledby={`${id}-heard`}>
        <span id={`${id}-heard`}>When Stenna hears</span>
        <small>Each way the model writes it. Press Enter after each one.</small>
        <span className="chipbox" onClick={(event) => { if (event.target === event.currentTarget) typed.current?.focus(); }}>
          {heard.map((phrase) => (
            <span key={phrase} className="chip">
              {phrase}
              <button type="button" aria-label={`Remove ${phrase}`}
                onClick={() => setHeard(heard.filter((h) => h !== phrase))}>
                <X size={12} aria-hidden="true" />
              </button>
            </span>
          ))}
          <input ref={typed} value={typing} autoFocus={heard.length === 0} aria-label="Add a way Stenna hears it"
            placeholder={heard.length > 0 ? "Add another" : kind === "fix" ? "cube ernetes" : "insert my address"}
            onChange={({ currentTarget }) => setTyping(currentTarget.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                addTyped();
              } else if (event.key === "Backspace" && typing === "" && heard.length > 0) {
                setHeard(heard.slice(0, -1));
              }
            }} />
        </span>
      </div>
      {common !== undefined && (
        <p className="word-warn">“{common}” is made of everyday words, so it may change normal speech.{kind === "fix" ? " Check the matches below." : ""}</p>
      )}

      <label className="word-field">
        <span>It writes</span>
        <small>{kind === "fix" ? "Exactly like this, capitals included." : "Can be several lines."}</small>
        {kind === "fix" ? (
          <input value={write} autoFocus={heard.length > 0} placeholder="Kubernetes"
            onChange={({ currentTarget }) => setWrite(currentTarget.value)} />
        ) : (
          <textarea rows={3} value={write} onChange={({ currentTarget }) => setWrite(currentTarget.value)} />
        )}
      </label>

      {kind === "fix" && preview !== undefined && phrases().length > 0 && (
        <PastMatches preview={preview} fixPast={fixPast} setFixPast={setFixPast} />
      )}
      {problem !== undefined && <p className="setting-problem" role="alert">{problem}</p>}

      <div className="word-actions">
        {rule !== null && (
          <button type="button" className="btn ghost first" onClick={() => setRemoving(true)}>Remove</button>
        )}
        <button type="button" className="btn ghost" onClick={close}>Cancel</button>
        <button type="submit" className="btn primary" disabled={phrases().length === 0 || write.trim() === ""}>
          {rule ? "Save" : "Add"}
        </button>
      </div>

      <Confirm open={removing} setOpen={setRemoving} title={`Remove this ${label}?`} action="Remove"
        confirm={() => void remove()}>
        {kind === "fix"
          ? "Past meetings go back to what the model wrote."
          : "Dictation stops expanding it."}
      </Confirm>
    </form>
  );
}

function PastMatches({ preview, fixPast, setFixPast }: {
  preview: HeardPreview;
  fixPast: boolean;
  setFixPast: (fix: boolean) => void;
}) {
  if (preview.matches === 0) {
    return <div className="word-found"><span className="muted">Not in your past meetings. It applies from now on.</span></div>;
  }
  const times = preview.matches === 1 ? "once" : `${preview.matches} times`;
  const meetings = preview.meetings === 1 ? "1 past meeting" : `${preview.meetings} past meetings`;
  return (
    <div className="word-found">
      <strong>Found {times} in {meetings}</strong>
      <ul>
        {preview.examples.map((example, i) => (
          <li key={i}>
            {example.before}<mark>{example.heard}</mark>{example.after}
            <span className="muted"> · {example.meeting}</span>
          </li>
        ))}
      </ul>
      <label className="check">
        <input type="checkbox" checked={fixPast} onChange={({ currentTarget }) => setFixPast(currentTarget.checked)} />
        Also fix {preview.matches === 1 ? "it" : "them"} in past meetings
      </label>
    </div>
  );
}

/** Where the phrases appear in past meetings, looked up once typing pauses. */
function usePreview(phrases: string[]): HeardPreview | undefined {
  const [preview, setPreview] = useState<HeardPreview>();
  const key = JSON.stringify(phrases);
  useEffect(() => {
    let current = true;
    const wait = setTimeout(() => {
      api.findHeard(JSON.parse(key) as string[]).then((found) => { if (current) setPreview(found); }, () => {});
    }, 250);
    return () => { current = false; clearTimeout(wait); };
  }, [key]);
  return preview;
}

/** Words common enough that a phrase made only of them may match normal speech. */
const EVERYDAY = new Set((
  "a an and are as at be but by do for from go goes he her him his i in is it me my no not of off on or our out " +
  "she so that the them they this to up us was we with you your sign check send post get got"
).split(" "));

function isEveryday(phrase: string): boolean {
  const words = phrase.toLowerCase().split(/[^\p{L}\p{N}']+/u).filter(Boolean);
  return words.length > 0 && words.every((word) => EVERYDAY.has(word));
}

function firstLine(text: string): string {
  return text.split("\n")[0] ?? text;
}
