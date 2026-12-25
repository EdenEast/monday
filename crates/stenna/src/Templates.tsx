import { Plus } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { NotesSettings, TemplateText } from "./bindings";
import { Confirm } from "./Confirm";

/** The template being edited. `null` is a new one. */
export type EditedTemplate = string | null;

/** The templates to pick from, as a list that opens the editor. `focus` was edited last. */
export function TemplateList({ settings, choose, edit, focus }: {
  settings: NotesSettings;
  choose: (template: string) => void;
  edit: (template: EditedTemplate) => void;
  focus: EditedTemplate | undefined;
}) {
  return (
    <>
      <div className="field">
        <div>
          <strong>Default template</strong>
          <small>Used for automatic notes; you can pick another per meeting.</small>
        </div>
        <TemplateSelect label="Default template" settings={settings} value={settings.template} choose={choose} />
      </div>
      <ul className="template-list">
        {settings.templates.map(({ id, name }) => (
          <li key={id}>
            <span>{name}</span>
            <button type="button" className="btn" aria-label={`Edit ${name}`} autoFocus={id === focus} onClick={() => edit(id)}>
              Edit
            </button>
          </li>
        ))}
      </ul>
      <button type="button" className="btn" autoFocus={focus === null} onClick={() => edit(null)}>
        <Plus size={14} aria-hidden="true" /> New template
      </button>
    </>
  );
}

export function TemplateSelect({ settings, value, choose, label, className }: {
  settings: NotesSettings;
  value: string;
  choose: (template: string) => void;
  label?: string;
  className?: string;
}) {
  return (
    <select className={className} aria-label={label} value={value} onChange={({ currentTarget }) => choose(currentTarget.value)}>
      {settings.templates.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
    </select>
  );
}

/** Edits one template. `close` is called once it is saved or deleted; `cancel` may ask first. */
export function TemplateEditor({ template, setDirty, close, cancel }: {
  template: EditedTemplate;
  setDirty: (dirty: boolean) => void;
  close: () => void;
  cancel: () => void;
}) {
  const [saved, setSaved] = useState<TemplateText>();
  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [problem, setProblem] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    let current = true;
    api.templateText(template).then((text) => {
      if (!current) return;
      setSaved(text);
      setName(text.name);
      setPrompt(text.prompt);
    }, (error: unknown) => { if (current) setProblem(String(error)); });
    return () => { current = false; };
  }, [template]);

  const dirty = saved !== undefined && (name !== saved.name || prompt !== saved.prompt);

  function editName(next: string) {
    setName(next);
    setDirty(saved !== undefined && (next !== saved.name || prompt !== saved.prompt));
  }

  function editPrompt(next: string) {
    setPrompt(next);
    setDirty(saved !== undefined && (name !== saved.name || next !== saved.prompt));
  }

  const builtIn = saved?.builtInPrompt ?? null;
  const own = template !== null && saved !== undefined && builtIn === null;
  const title = template === null ? "New template" : saved ? `Edit ${saved.name}` : "Edit template";

  function finish(request: Promise<unknown>) {
    setBusy(true);
    setProblem(undefined);
    request.then(close, (error: unknown) => {
      setBusy(false);
      setProblem(String(error));
    });
  }

  function insert(text: string) {
    const element = field.current;
    if (!element) return;
    element.setRangeText(text, element.selectionStart, element.selectionEnd, "end");
    editPrompt(element.value);
    element.focus();
  }

  return (
    <>
      <form className="template-editor" onSubmit={(event) => { event.preventDefault(); finish(api.saveTemplate(template, name, prompt)); }}>
        <div className="dbody-head"><h3>{title}</h3></div>
        {saved && (
          <>
            {builtIn === null && (
              <label>
                Name
                <input value={name} autoFocus={template === null} placeholder="Weekly review"
                  onChange={({ currentTarget }) => editName(currentTarget.value)} />
              </label>
            )}
            <label>
              Prompt
              <textarea ref={field} rows={12} value={prompt} autoFocus={template !== null}
                onChange={({ currentTarget }) => editPrompt(currentTarget.value)} />
            </label>
            <p>
              Each <code>## Heading</code> line is a section of the summary. End a heading with <code>(tasks)</code> to make its
              items tasks. Without headings, the summary has Summary, Decisions and Action items.
            </p>
            <div className="placeholders" role="group" aria-label="Insert a placeholder">
              {saved.placeholders.map(({ text, meaning }) => (
                <button key={text} type="button" className="btn" title={`Becomes ${meaning}`} onClick={() => insert(text)}>
                  {text}
                </button>
              ))}
            </div>
            {!prompt.includes("{{TRANSCRIPT}}") && (
              <p>
                Without {"{{TRANSCRIPT}}"}, the transcript goes {/^## /m.test(prompt) ? "before the first section" : "at the end"}.
              </p>
            )}
          </>
        )}
        {problem !== undefined && <p className="setting-problem" role="alert">{problem}</p>}
        <div className="dialog-actions">
          {builtIn !== null && (
            <button type="button" className="btn first" disabled={prompt.trim() === builtIn.trim()}
              onClick={() => editPrompt(builtIn)}>
              Restore default
            </button>
          )}
          {own && (
            <button type="button" className="btn first" disabled={busy} onClick={() => setDeleting(true)}>
              Delete template…
            </button>
          )}
          <button type="button" className="btn" onClick={cancel}>{dirty ? "Cancel" : "Back"}</button>
          <button type="submit" className="btn primary"
            disabled={busy || !dirty || !prompt.trim() || (builtIn === null && !name.trim())}>
            Save
          </button>
        </div>
      </form>
      {own && (
        <Confirm open={deleting} setOpen={setDeleting} title={`Delete “${saved.name}”?`} action="Delete template"
          confirm={() => finish(api.deleteTemplate(template))}>
          Notes already written with it are kept.
        </Confirm>
      )}
    </>
  );
}
