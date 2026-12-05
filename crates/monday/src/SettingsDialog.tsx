import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Devices, NotesChoice, NotesSettings as NotesPreferences, Overview, SettingChange, ShortcutName, ShortcutSetting } from "./bindings";
import { Confirm, TemplateEditor, TemplateList, type EditedTemplate } from "./Templates";

type Run = (request: Promise<unknown>) => void;

export function SettingsDialog({ open, setOpen, overview, run }: {
  open: boolean; setOpen: (open: boolean) => void; overview: Overview; run: Run;
}) {
  // The template in the editor, which takes the place of the settings.
  const [editing, setEditing] = useState<EditedTemplate>();
  // The last one there, which takes the focus back.
  const [edited, setEdited] = useState<EditedTemplate>();
  const [dirty, setDirty] = useState(false);
  const [leaving, setLeaving] = useState<"editor" | "dialog">();
  function edit(template: EditedTemplate) {
    setEditing(template);
    setEdited(template);
    setDirty(false);
  }
  function leave(what: "editor" | "dialog") {
    setEditing(undefined);
    setLeaving(undefined);
    if (what === "dialog") {
      setEdited(undefined);
      setOpen(false);
    }
  }
  /** Unsaved changes are never lost without asking. */
  const askToLeave = (what: "editor" | "dialog") => editing !== undefined && dirty ? setLeaving(what) : leave(what);

  return <Dialog open={open} onOpenChange={(wanted) => wanted ? setOpen(true) : askToLeave("dialog")}>
    <DialogBackdrop className="backdrop" />
    <DialogContent className="dialog settings" data-agent-hidden="">
      {editing !== undefined
        ? <TemplateEditor template={editing} setDirty={setDirty} close={() => leave("editor")} cancel={() => askToLeave("editor")} />
        : <>
            <DialogTitle>Settings</DialogTitle>
            {/* Reads the devices each time it opens. */}
            {open && <Settings overview={overview} run={run} edit={edit} edited={edited} />}
          </>}
      <Confirm open={leaving !== undefined} setOpen={(open) => { if (!open) setLeaving(undefined); }}
        title="Discard your changes?" action="Discard changes" confirm={() => { if (leaving) leave(leaving); }}>
        The template keeps its last saved text.
      </Confirm>
      <DialogClose className="dialog-close" aria-label="Close"><X size={16} /></DialogClose>
    </DialogContent>
  </Dialog>;
}

function Settings({ overview: { settings, recording }, run, edit, edited }: {
  overview: Overview; run: Run; edit: (template: EditedTemplate) => void; edited: EditedTemplate | undefined;
}) {
  const [devices, setDevices] = useState<Devices>();
  const [gpuProblem, setGpuProblem] = useState<string | null>(null);
  const change = (change: SettingChange) => run(api.changeSetting(change));
  const refresh = () => run(api.devices().then(setDevices));
  useEffect(() => { refresh(); }, []);
  useEffect(() => {
    if (settings.gpu) run(api.gpuProblem().then(setGpuProblem));
  }, [settings.gpu, run]);

  const refreshRow = <div className="setting-row">
    <button className="secondary" onClick={refresh}>Refresh devices</button>
    {recording && <small>Device changes apply to the next recording.</small>}
  </div>;
  // The phone records only its microphone and has no global shortcuts or
  // folder picker (ARCHITECTURE D6).
  const { mobile } = settings;

  return <>
    {!mobile && <>
      <Section title="Recording shortcut" hint="Starts and stops recording from any app.">
        <Shortcut which="record" setting={settings.record} own={settings.ownShortcuts} command="toggle" run={run} change={change} />
      </Section>
      <Section title="Pause shortcut" hint="Pauses and resumes a recording. Nothing is recorded while paused.">
        <Shortcut which="pause" setting={settings.pause} own={settings.ownShortcuts} command="pause" run={run} change={change} />
      </Section>
    </>}
    <Section title="Microphone" hint="Recorded as “Me”.">
      <DeviceSelect label="Microphone" chosen={settings.mic} names={devices?.inputs ?? []} choose={(device) => change({ kind: "mic", device })} />
      {mobile && refreshRow}
    </Section>
    {!mobile && <Section title="Output" hint="Monday records what plays here, and plays meeting audio here.">
      <DeviceSelect label="Output" chosen={settings.output} names={devices?.outputs ?? []} choose={(device) => change({ kind: "output", device })} />
      {refreshRow}
    </Section>}
    <NotesSettings settings={settings.notes} mobile={mobile} change={change} />
    <Section title="Note templates" hint="The prompts notes are written with. The default is used for automatic notes, and can be changed for each meeting.">
      <TemplateList settings={settings.notes} edit={edit} focus={edited} choose={(template) => change({ kind: "notesTemplate", template })} />
    </Section>
    {!mobile && <Section title="Save meetings as Markdown" hint="Each meeting is saved in this folder once it is ready, such as an Obsidian vault.">
      <p className="setting-value">{settings.exportFolder ?? "Off"}</p>
      <div className="setting-row">
        <button className="secondary" onClick={() => run(api.chooseExportFolder())}>Choose folder…</button>
        {settings.exportFolder !== null && <button className="secondary" onClick={() => change({ kind: "exportOff" })}>Turn off</button>}
      </div>
    </Section>}
    {settings.gpuSupported && <Section title="Speech processing" hint="The graphics card frees up the processor but is rarely faster. Applies to the next recording.">
      <select aria-label="Speech processing" value={settings.gpu ? "gpu" : "cpu"}
        onChange={({ currentTarget }) => change({ kind: "gpu", on: currentTarget.value === "gpu" })}>
        <option value="cpu">Processor (CPU)</option>
        <option value="gpu">Graphics card (GPU)</option>
      </select>
      {settings.gpu && gpuProblem !== null && <p className="setting-problem">The CPU will be used: {gpuProblem}</p>}
    </Section>}
  </>;
}

/** `cli` runs a command-line tool, which the phone does not have. */
const notesChoices: ReadonlyArray<{ value: NotesChoice; label: string; cli: boolean }> = [
  { value: "off", label: "Off", cli: false },
  { value: "ollama", label: "Ollama", cli: false },
  { value: "claude", label: "Claude", cli: true },
  { value: "codex", label: "Codex", cli: true },
];

function NotesSettings({ settings, mobile, change }: {
  settings: NotesPreferences; mobile: boolean; change: (change: SettingChange) => void;
}) {
  const choices = notesChoices.filter(({ cli }) => !(mobile && cli));
  return <Section title="Meeting notes" hint="Write a summary, decisions and action items from a completed transcript.">
    <select aria-label="Notes provider" value={settings.choice} onChange={({ currentTarget }) => {
      const choice = choices.find(({ value }) => value === currentTarget.value);
      if (choice) change({ kind: "notes", choice: choice.value });
    }}>
      {choices.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
    </select>
    {settings.choice === "ollama" && <OllamaSettings settings={settings} change={change} />}
    {(settings.choice === "claude" || settings.choice === "codex") && <p className="setting-row">
      Uses your signed-in {settings.choice === "claude" ? "Claude Code" : "Codex"} CLI. The transcript goes to {settings.recipient} when you send it from a meeting.
    </p>}
  </Section>;
}

function OllamaSettings({ settings, change }: { settings: NotesPreferences; change: (change: SettingChange) => void }) {
  const [result, setResult] = useState<{ models: string[] } | { error: string }>();
  const [refresh, setRefresh] = useState(0);
  useEffect(() => {
    let current = true;
    setResult(undefined);
    api.ollamaModels().then(
      (models) => { if (current) setResult({ models }); },
      (error: unknown) => { if (current) setResult({ error: String(error) }); },
    );
    return () => { current = false; };
  }, [refresh]);

  const chosen = settings.ollamaModel;
  const models = result && "models" in result ? result.models : [];
  return <>
    <div className="setting-row">
      <label className="note-model">Ollama model
        <select value={chosen ?? ""} onChange={({ currentTarget }) => change({ kind: "ollamaModel", model: currentTarget.value })}>
          <option value="" disabled>Choose an Ollama model</option>
          {models.map((model) => <option key={model} value={model}>{model}</option>)}
          {chosen !== null && !models.includes(chosen) && <option value={chosen}>{chosen}</option>}
        </select>
      </label>
      <button className="secondary" onClick={() => setRefresh((count) => count + 1)} disabled={result === undefined}>Refresh models</button>
    </div>
    {result === undefined && <p role="status">Looking for Ollama models…</p>}
    {result && "error" in result && <p className="setting-problem" role="alert">{result.error}</p>}
    {result && "models" in result && models.length === 0 && <p>Ollama has no models. Install one with <code>ollama pull</code>, then refresh.</p>}
    {chosen !== null && (settings.recipient === null
      ? <label className="setting-row"><input type="checkbox" checked={settings.autoNotes}
          onChange={({ currentTarget }) => change({ kind: "autoNotes", on: currentTarget.checked })} />
          Write notes automatically when a meeting is ready
        </label>
      : <p className="setting-row">This Ollama runs on another computer. The transcript goes there when you send it from a meeting.</p>)}
  </>;
}

function Section({ title, hint, children }: { title: string; hint: string; children: ReactNode }) {
  return <section className="setting"><h3>{title}</h3><p>{hint}</p>{children}</section>;
}

/** A chosen device that is unplugged stays chosen. */
function DeviceSelect({ label, chosen, names, choose }: {
  label: string; chosen: string | null; names: readonly string[]; choose: (device: string | null) => void;
}) {
  return <select aria-label={label} value={chosen ?? ""} onChange={({ currentTarget }) => choose(currentTarget.value || null)}>
    <option value="">System default</option>
    {names.map((name) => <option key={name} value={name}>{name}</option>)}
    {chosen !== null && !names.includes(chosen) && <option value={chosen}>{chosen} (not connected)</option>}
  </select>;
}

const modifierKeys = new Set(["Control", "Alt", "Shift", "Meta", "AltGraph"]);

function Shortcut({ which, setting, own, command, run, change }: {
  which: ShortcutName; setting: ShortcutSetting; own: boolean; command: string; run: Run; change: (change: SettingChange) => void;
}) {
  const [problem, setProblem] = useState<string>();
  const { capturing } = setting;

  useEffect(() => {
    if (!capturing) return;
    setProblem(undefined);
    const cancel = () => run(api.captureShortcut(null));
    function press(event: KeyboardEvent) {
      // Before the dialog, which closes on Escape.
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === "Escape") return cancel();
      if (modifierKeys.has(event.key)) return;
      const held = { control: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, platform: event.metaKey };
      api.recordShortcut(which, held, event.code).catch((error: unknown) => setProblem(String(error)));
    }
    window.addEventListener("keydown", press, true);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", press, true);
      window.removeEventListener("blur", cancel);
      // Also when the dialog closes, so the old shortcut works again.
      cancel();
    };
  }, [capturing, which, run]);

  if (!own) {
    return <p>Wayland gives shortcuts to your desktop. Bind a key there to <code>monday {command}</code>, such as {setting.defaultKeys}.</p>;
  }
  return <>
    <div className="setting-row">
      {capturing ? <span className="setting-value">Press the new shortcut… (Esc to cancel)</span> : <kbd>{setting.keys}</kbd>}
      <button className="secondary" onClick={() => run(api.captureShortcut(capturing ? null : which))}>{capturing ? "Cancel" : "Change"}</button>
      {!capturing && setting.keys !== setting.defaultKeys &&
        <button className="secondary" onClick={() => change({ kind: "defaultShortcut", which })}>Use {setting.defaultKeys}</button>}
    </div>
    {(capturing ? problem : setting.error) && <p className="setting-problem">{capturing ? problem : setting.error}</p>}
  </>;
}
