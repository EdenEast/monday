import { RefreshCw } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { api } from "./api";
import type { Overview, SettingChange } from "./bindings";

type Section = Overview["settings"]["obsidian"];
/** The section as the page sends it: checked together by the shell. */
type Draft = Omit<Section, "error">;

/** Desktop only: Monday writes meeting notes through Obsidian's command line. */
export function ObsidianPage({ settings, change }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
}) {
  const saved = settings.obsidian;
  const vaultId = useId();
  const folderId = useId();
  const nameId = useId();
  const [vault, setVault] = useState(saved.vault);
  const [folder, setFolder] = useState(saved.folder);
  const [name, setName] = useState(saved.name);
  useEffect(() => setVault(saved.vault), [saved.vault]);
  useEffect(() => setFolder(saved.folder), [saved.folder]);
  useEffect(() => setName(saved.name), [saved.name]);

  const [templates, setTemplates] = useState<{ names: string[] } | { error: string }>();
  const [loading, setLoading] = useState(false);

  function send(next: Partial<Draft>) {
    const draft: Draft = { ...saved, vault, folder, name, ...next };
    change({
      kind: "obsidian",
      on: draft.on,
      vault: draft.vault,
      folder: draft.folder,
      name: draft.name,
      template: draft.template,
      create: draft.createOnRecord,
      transcript: draft.includeTranscript,
    });
  }

  const dirty = vault !== saved.vault || folder !== saved.folder || name !== saved.name;

  async function loadTemplates() {
    setLoading(true);
    try {
      setTemplates({ names: await api.obsidianTemplates() });
    } catch (error) {
      setTemplates({ error: String(error) });
    } finally {
      setLoading(false);
    }
  }

  const names = templates && "names" in templates ? templates.names : [];
  const chosen = saved.template;

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Obsidian</h3>
          <div className="sub">Keep each meeting's notes in your vault, next to your own.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Meeting notes in Obsidian</strong>
          <small>
            Needs Obsidian 1.15.1 or newer, with Settings → General → Command line interface turned on. Monday only updates its own section of each note.
          </small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Meeting notes in Obsidian"
          aria-checked={saved.on} onClick={() => send({ on: !saved.on })} />
      </div>

      <form className="field" style={{ alignItems: "flex-start" }}
        onSubmit={(event) => { event.preventDefault(); send({}); }}
        onBlur={(event) => {
          if (dirty && !event.currentTarget.contains(event.relatedTarget as Node | null)) send({});
        }}>
        <div style={{ flex: 1 }}>
          <strong>Where notes go</strong>
          <small>
            Note title uses <code>{"{date}"}</code>, <code>{"{time}"}</code>, <code>{"{title}"}</code>, or a date format like <code>{"{{YYYY-MM-DD}}"}</code>.
            Leave the vault empty to use the one open in Obsidian.
          </small>
          <div className="obsidian-fields">
            <label className="obsidian-field" htmlFor={vaultId}>
              <span>Vault</span>
              <input id={vaultId} type="text" placeholder="Vault open in Obsidian" spellCheck={false}
                value={vault} onChange={({ currentTarget }) => setVault(currentTarget.value)} />
            </label>
            <label className="obsidian-field" htmlFor={folderId}>
              <span>Location</span>
              <input id={folderId} type="text" placeholder="Vault root" spellCheck={false}
                value={folder} onChange={({ currentTarget }) => setFolder(currentTarget.value)} />
            </label>
            <label className="obsidian-field" htmlFor={nameId}>
              <span>Note title</span>
              <input id={nameId} type="text" spellCheck={false}
                value={name} onChange={({ currentTarget }) => setName(currentTarget.value)} />
            </label>
          </div>
          {saved.error && <p className="setting-problem" role="alert" style={{ marginTop: 6 }}>{saved.error}</p>}
        </div>
        <div className="field-ctl">
          <button type="submit" className="btn" disabled={!dirty}>Save</button>
        </div>
      </form>

      <div className="field" style={{ alignItems: "flex-start" }}>
        <div style={{ flex: 1 }}>
          <strong>Template for new notes</strong>
          <small>One of the vault's templates. Monday adds its properties and its block below.</small>
          <div style={{ display: "flex", gap: 8, marginTop: 8, flexWrap: "wrap" }}>
            <select aria-label="Template for new notes" value={chosen ?? ""}
              onChange={({ currentTarget }) => send({ template: currentTarget.value || null })}>
              <option value="">No template</option>
              {names.map((t) => <option key={t} value={t}>{t}</option>)}
              {chosen !== null && !names.includes(chosen) && <option value={chosen}>{chosen}</option>}
            </select>
            <button type="button" className="btn" disabled={!saved.on || loading} onClick={() => void loadTemplates()}>
              <RefreshCw size={13} aria-hidden="true" /> {loading ? "Asking Obsidian…" : "Load templates"}
            </button>
          </div>
          {templates && "error" in templates && (
            <p className="setting-problem" role="alert" style={{ marginTop: 6 }}>{templates.error}</p>
          )}
          {templates && "names" in templates && templates.names.length === 0 && (
            <small>The vault has no templates. Set a templates folder in Obsidian's Templates plugin.</small>
          )}
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Make a note when recording starts</strong>
          <small>Creates and opens a note in Obsidian when recording starts, if the meeting has no note yet.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Make a note when recording starts"
          aria-checked={saved.createOnRecord} onClick={() => send({ createOnRecord: !saved.createOnRecord })} />
      </div>

      <div className="field">
        <div>
          <strong>Include the transcript</strong>
          <small>Adds a collapsible transcript below the summary. Also updates notes Monday already made.</small>
        </div>
        <button type="button" className="toggle" role="switch" aria-label="Include the transcript"
          aria-checked={saved.includeTranscript} onClick={() => send({ includeTranscript: !saved.includeTranscript })} />
      </div>
    </>
  );
}
