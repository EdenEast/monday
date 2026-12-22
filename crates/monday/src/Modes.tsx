// Dictation modes: the list on the Dictation page, and the editor of one.
// A mode is saved as it is changed, so there is no Save button.
import { ChevronDown, ChevronLeft, ChevronRight, Cloud, Download, Lock, Plus, TriangleExclamationPoint, Upload, X } from "lucide-react";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import { AppPicker, appKey } from "./AppPicker";
import type { CleanupModelInfo, CleanupStyle, DictationMode, LanguageModel, ModeInfo, Overview, Pack, Runner, SettingChange, SpeechModel, Way } from "./bindings";
import { Confirm } from "./Confirm";
import { LanguagePicker } from "./LanguagePicker";
import { languageName, readinessText, useHarnesses } from "./providers";
import { SettingsImportDialog, formatImportSummary, useSettingsTransfer } from "./SettingsTransfer";
import { useShell } from "./shell";
import { appName, fileSize, keyLabel, percent } from "./text";

type Run = (request: Promise<unknown>) => void;

const ways: readonly { id: Way; name: string; about: string }[] = [
  { id: "exact", name: "Exact words", about: "Types what it heard, with no cleanup." },
  { id: "tidy", name: "Tidy up", about: "Removes filler words, repeats and false starts. Keeps your wording." },
  { id: "instructions", name: "My instructions", about: "Rewrites what you said using your instructions." },
];

const stylings: readonly { id: CleanupStyle["styling"]; name: string }[] = [
  { id: "casual", name: "Casual" },
  { id: "semi-casual", name: "Semi-casual" },
  { id: "semi-formal", name: "Semi-formal" },
  { id: "formal", name: "Formal" },
];

const thinkingLevels = [
  { id: "low", name: "Low" },
  { id: "medium", name: "Medium" },
  { id: "high", name: "High" },
] as const;

type Starter = { name: string; about: string; mode: { way: Way; style?: CleanupStyle } };
const starters: readonly Starter[] = [
  { name: "Chat", about: "Relaxed and lowercase, for quick messages.",
    mode: { way: "tidy", style: { styling: "casual", structure: "prose", context: "general" } } },
  { name: "Email", about: "A greeting and a sign-off on lines of their own.",
    mode: { way: "tidy", style: { styling: "semi-formal", structure: "lists", context: "email" } } },
  { name: "Exact words", about: "Every word as you said it, “um” included.", mode: { way: "exact" } },
  { name: "My own instructions", about: "Tell a language model how to write it.", mode: { way: "instructions" } },
];

/** The voice menu's last option, which opens Settings instead of choosing a model. */
const moreModels = "more";

/** Spokenly Cleanup 1 cannot be asked for lists or an email's layout. */
const noLayout = ({ runsOn, model }: LanguageModel) => runsOn === "device" && model === "cleanup1";

/** Changes to the modes go one after another, so an older one never lands last. */
let sending: Promise<unknown> = Promise.resolve();
function send(change: SettingChange) {
  const sent = sending.then(() => api.changeSetting(change));
  sending = sent.catch(() => {});
  return sent;
}

type Screen = { at: "list" } | { at: "new" } | { at: "edit"; mode: DictationMode };

/** The modes, inside the rest of the Dictation page (`home`), which makes way while one is edited. */
export function ModesArea({ overview, run, home }: { overview: Overview; run: Run; home: (modes: ReactNode) => ReactNode }) {
  const [screen, setScreen] = useState<Screen>({ at: "list" });
  const { modes } = overview.settings.dictation;
  const back = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const was = useRef(screen);
  // The control that had focus is gone, so the next one to use gets it.
  useEffect(() => {
    const left = was.current;
    if (left === screen) return;
    was.current = screen;
    if (screen.at !== "list") {
      back.current?.closest(".note-scroll")?.scrollTo({ top: 0 });
      back.current?.focus();
    } else {
      const row = left.at === "edit" ? list.current?.querySelector<HTMLElement>(`[data-mode="${left.mode.id}"]`) : null;
      (row ?? list.current?.querySelector<HTMLElement>("button"))?.focus();
    }
  }, [screen]);

  function add(starter: Starter) {
    const everyday = modes[0]!.mode;
    // Recent dictations may name a mode that was deleted, so its id is not used again.
    const used = [...modes.map(({ mode }) => mode.id), ...overview.dictations.map(({ mode }) => mode ?? 0)];
    const base = starter.mode.way === "instructions" ? "New mode" : starter.name;
    const taken = new Set(modes.map(({ mode }) => mode.name));
    let name = base;
    for (let n = 2; taken.has(name); n++) name = `${base} ${n}`;
    const mode: DictationMode = {
      ...everyday, instructions: "", ...starter.mode,
      id: Math.max(...used) + 1, name, language: modelFor(starter.mode.way, everyday.language, overview.models.cleanup),
    };
    run(send({ kind: "saveMode", mode }));
    setScreen({ at: "edit", mode });
  }

  if (screen.at === "list") {
    return home(
      <div ref={list}>
        <ModeList overview={overview} add={() => setScreen({ at: "new" })} edit={(mode) => setScreen({ at: "edit", mode })} />
      </div>,
    );
  }
  const backButton = (
    <button ref={back} type="button" className="btn ghost mode-back" onClick={() => setScreen({ at: "list" })}>
      <ChevronLeft size={15} aria-hidden="true" /> Dictation
    </button>
  );
  if (screen.at === "new") {
    return (
      <>
        {backButton}
        <h1 className="mode-title">Add a mode</h1>
        <p className="lead">Pick the closest one. You can change everything after.</p>
        <ul className="mode-list">
          {starters.map((starter) => (
            <li key={starter.name}>
              <button type="button" onClick={() => add(starter)}>
                <span><strong>{starter.name}</strong><small>{starter.about}</small></span>
                <ChevronRight size={16} aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      </>
    );
  }
  return (
    <ModeEditor key={screen.mode.id} initial={screen.mode} overview={overview} run={run} back={backButton}
      leave={() => setScreen({ at: "list" })} />
  );
}

/** What a mode does, in a few words. */
function describe({ way, style, language }: DictationMode): string {
  if (way === "exact") return "Exact words";
  if (way === "instructions") return "Your instructions";
  const plain = noLayout(language);
  return [
    "Tidied",
    stylings.find(({ id }) => id === style.styling)?.name.toLowerCase(),
    !plain && style.context === "email" && "email layout",
    !plain && style.structure === "lists" && "lists",
  ].filter(Boolean).join(" · ");
}

function ModeList({ overview, add, edit }: { overview: Overview; add: () => void; edit: (mode: DictationMode) => void }) {
  const { settings, models } = overview;
  const { modes, keepPicked } = settings.dictation;
  const { list: known } = useHarnesses(false);
  const { busy, status, setStatus, problem, setProblem, preview, setPreview, runExport, runPickImport } = useSettingsTransfer("modes");
  const keys = keyLabel(settings.changeMode.keys);
  const modelsOf = ({ mode }: ModeInfo) => [
    models.speech.find(({ id }) => id === (mode.voice ?? models.inUse))?.name ?? mode.voice,
    mode.way !== "exact" && languageName(mode.language, models.cleanup, known),
  ].filter(Boolean).join(" + ");

  return (
    <section className="modes-list">
      <div className="doc-head">
        <h2>Modes</h2>
        <div className="doc-head-acts">
          <button type="button" className="btn ghost" disabled={busy} onClick={() => void runPickImport()}>
            <Upload size={14} aria-hidden="true" /> Import
          </button>
          <button type="button" className="btn ghost" disabled={busy} onClick={() => void runExport({
            includeSettings: false,
            includeModes: true,
            includeWordList: false,
            appearance: null,
            reading: null,
          }, "modes")}>
            <Download size={14} aria-hidden="true" /> Export
          </button>
          <button type="button" className="btn" onClick={add}><Plus size={15} aria-hidden="true" /> Add a mode</button>
        </div>
      </div>
      {status !== undefined && <p className="transfer-status" role="status">{status}</p>}
      {problem !== undefined && <p className="setting-problem" role="alert">{problem}</p>}
      <SettingsImportDialog
        preview={preview}
        scope="modes"
        onClose={() => setPreview(null)}
        onImported={(result) => {
          setStatus(formatImportSummary(result));
          if (result.warnings.length > 0) setProblem(result.warnings.join(" "));
        }}
      />
      <ul className="mode-list">
        {modes.map((info) => (
          <li key={info.mode.id}>
            <button type="button" data-mode={info.mode.id} onClick={() => edit(info.mode)}>
              <span>
                <strong>{info.mode.name}</strong>
                <small>{describe(info.mode)}</small>
                <small>
                  {modelsOf(info)}
                  {info.to !== "thisDevice" && <Cloud size={13} role="img" aria-label="Leaves this device" />}
                </small>
              </span>
              <span className="where">
                {info.everyday ? "Everywhere else" : info.apps.map(appName).join(", ") || "When you pick it"}
              </span>
              <ChevronRight size={16} aria-hidden="true" />
            </button>
          </li>
        ))}
      </ul>
      <p className="mode-note">
        The app you are in picks the mode. To {keepPicked ? "pick another" : "use another one once"},{" "}
        {settings.shortcuts === "external" ? <>bind a key to <code>monday change-mode</code> and press it</>
          : keys !== "" ? <>press <kbd>{keys}</kbd></>
          : "click the mode’s name on the overlay"} while you talk.
      </p>
    </section>
  );
}

/** The language model for `way`: the one in use, or a model on this device that can do it. */
function modelFor(way: Way, language: LanguageModel, device: readonly CleanupModelInfo[]): LanguageModel {
  if (way !== "instructions" || language.runsOn !== "device") return language;
  const able = device.filter((model) => model.followsInstructions);
  if (able.some(({ id }) => id === language.model)) return language;
  const model = able.find(({ installed }) => installed) ?? able[0];
  return model ? { runsOn: "device", model: model.id, thinking: null } : language;
}

/**
 * A mode being changed. Choices are saved at once, and typing when it pauses.
 * Choices made elsewhere, as in the setup guide, are taken from `saved`.
 */
function useDraft(initial: DictationMode, saved: DictationMode | undefined, run: Run) {
  const [draft, setDraft] = useState(initial);
  const latest = useRef(initial);
  const unsaved = useRef(false);
  const sendingNow = useRef(0);
  const timer = useRef<number>(undefined);
  function save() {
    window.clearTimeout(timer.current);
    if (!unsaved.current) return;
    unsaved.current = false;
    sendingNow.current += 1;
    run(send({ kind: "saveMode", mode: latest.current }).finally(() => { sendingNow.current -= 1; }));
  }
  function edit(patch: Partial<DictationMode>, typing = false) {
    latest.current = { ...latest.current, ...patch };
    unsaved.current = true;
    setDraft(latest.current);
    if (!typing) return save();
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(save, 500);
  }
  function discard() {
    window.clearTimeout(timer.current);
    unsaved.current = false;
  }
  // The name and instructions are only typed here, and may be ahead of `saved`.
  const choices = saved && JSON.stringify({ ...saved, name: "", instructions: "" });
  useEffect(() => {
    if (!saved || sendingNow.current > 0) return;
    const { name, instructions } = latest.current;
    latest.current = { ...saved, name, instructions };
    setDraft(latest.current);
  }, [choices]);
  const saveNow = useRef(save);
  saveNow.current = save;
  useEffect(() => () => saveNow.current(), []);
  return { draft, edit, save, discard };
}

function ModeEditor({ initial, overview, run, back, leave }: {
  initial: DictationMode;
  overview: Overview;
  run: Run;
  back: ReactNode;
  leave: () => void;
}) {
  const { openSettings } = useShell();
  const { models, settings } = overview;
  const { modes } = settings.dictation;
  const { draft, edit, save, discard } = useDraft(initial, modes.find(({ mode }) => mode.id === initial.id)?.mode, run);
  const [deleting, setDeleting] = useState(false);
  const [switched, setSwitched] = useState<string>();
  const [picking, setPicking] = useState(false);
  const instructionsId = useId();
  const { way, style, language } = draft;
  const { list: known } = useHarnesses(way !== "exact" && language.runsOn !== "device" && language.runsOn !== "ollama");
  const info = modes.find(({ mode }) => mode.id === draft.id);
  const everyday = modes[0]!.mode;
  const plain = noLayout(language);
  const harness = known.find(({ id }) => id === language.runsOn);
  const nameOf = (model: LanguageModel) => languageName(model, models.cleanup, known);
  const restyle = (patch: Partial<CleanupStyle>) => edit({ style: { ...style, ...patch } });

  function chooseWay(to: Way) {
    const fitting = modelFor(to, language, models.cleanup);
    setSwitched(fitting === language ? undefined : `${nameOf(language)} can only tidy, so this mode now uses ${nameOf(fitting)}.`);
    edit({ way: to, language: fitting });
  }

  const recordings = models.speech.find(({ id }) => id === models.inUse);
  const voice = models.speech.find(({ id }) => id === draft.voice);
  const onDevice = models.cleanup.find(({ id }) => language.runsOn === "device" && id === language.model);

  return (
    <div className="mode-editor">
      <div className="doc-head">
        {back}
        {info?.everyday !== true && (
          <button type="button" className="btn ghost" onClick={() => setDeleting(true)}>Delete mode</button>
        )}
      </div>
      <input className="mode-name" aria-label="Mode name" value={draft.name} maxLength={40}
        onChange={({ currentTarget }) => edit({ name: currentTarget.value }, true)}
        onBlur={() => {
          if (draft.name.trim() === "") edit({ name: info?.mode.name ?? initial.name });
          else save();
        }} />

      <section>
        <h2>Apps</h2>
        {info?.everyday
          ? <p className="mode-note">Default for all other apps.</p>
          : <ModeApps id={draft.id} modes={modes} everyday={everyday.name} run={run} />}
      </section>

      <section>
        <h2>Cleanup</h2>
        <div className="seg" role="group" aria-label="Cleanup">
          {ways.map(({ id, name }) => (
            <button key={id} type="button" aria-pressed={way === id} onClick={() => chooseWay(id)}>{name}</button>
          ))}
        </div>
        <p className="mode-note">{ways.find(({ id }) => id === way)?.about}</p>
        {way === "tidy" && (
          <div>
            <div className="field">
              <div>
                <strong>Style</strong>
              </div>
              <div className="seg" role="group" aria-label="Style">
                {stylings.map(({ id, name }) => (
                  <button key={id} type="button" aria-pressed={style.styling === id} onClick={() => restyle({ styling: id })}>{name}</button>
                ))}
              </div>
            </div>
            <div className="field">
              <div>
                <strong>Make lists</strong>
                <small>{plain ? "This language model does not make lists." : "Turns three or more items into bullet points."}</small>
              </div>
              <button type="button" className="toggle" role="switch" aria-label="Make lists" disabled={plain}
                aria-checked={!plain && style.structure === "lists"}
                onClick={() => restyle({ structure: style.structure === "lists" ? "prose" : "lists" })} />
            </div>
            <div className="field">
              <div>
                <strong>Write as an email</strong>
                <small>{plain ? "This language model does not lay out emails." : "Puts the greeting and sign-off on separate lines."}</small>
              </div>
              <button type="button" className="toggle" role="switch" aria-label="Write as an email" disabled={plain}
                aria-checked={!plain && style.context === "email"}
                onClick={() => restyle({ context: style.context === "email" ? "general" : "email" })} />
            </div>
          </div>
        )}
        {way === "instructions" && (
          <div className="mode-instructions">
            <label htmlFor={instructionsId}>Instructions</label>
            <textarea id={instructionsId} value={draft.instructions} rows={4} onBlur={save}
              placeholder="For example: Turn what I say into one to-do. Start with who does it."
              onChange={({ currentTarget }) => edit({ instructions: currentTarget.value }, true)} />
            {draft.instructions.trim() === "" && <small>Until you write some, this mode types your exact words.</small>}
          </div>
        )}
      </section>

      <section>
        <h2>Models</h2>
        <div>
          <div className="field">
            <div>
              <strong>Voice model</strong>
              <small>{(voice ?? recordings)?.languages ? `${(voice ?? recordings)!.languages} · On this device` : "On this device"}</small>
              {voice && !voice.installed && <MissingModel model={voice} overview={overview} run={run} />}
            </div>
            <select aria-label="Voice model" value={draft.voice ?? ""}
              onChange={({ currentTarget: { value } }) => {
                if (value === moreModels) openSettings("models");
                else edit({ voice: value === "" ? null : value as SpeechModel });
              }}>
              <option value="">Same as recordings{recordings && ` (${recordings.name})`}</option>
              {models.speech.filter(({ id, installed }) => installed || id === draft.voice)
                .map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
              <option value={moreModels}>Get more models…</option>
            </select>
          </div>
          {way === "exact" ? (
            <div className="field">
              <div>
                <strong>Language model</strong>
                <small>Not used. Exact words go straight to your app.</small>
              </div>
            </div>
          ) : (
            <div className="field">
              <div>
                <strong>Language model</strong>
                <Destination runsOn={language.runsOn} elsewhere={info?.to === "anotherComputer"} />
                {onDevice && !onDevice.installed && <MissingModel model={onDevice} overview={overview} run={run} />}
                {harness && harness.readiness.kind !== "ready" && (
                  <p className="mode-missing">
                    <TriangleExclamationPoint size={14} aria-hidden="true" />
                    <span>{harness.name}: {readinessText(harness.readiness).toLowerCase()}. Until that is fixed, Monday pastes your exact words.</span>
                  </p>
                )}
                {switched && <small role="status">{switched}</small>}
              </div>
              <button type="button" className="btn pickbtn" aria-expanded={picking}
                aria-label={`Language model: ${nameOf(language)}`} onClick={() => setPicking(!picking)}>
                <span>{nameOf(language)}</span> <ChevronDown size={14} aria-hidden="true" />
              </button>
              {picking && (
                <LanguagePicker language={language} follow={way === "instructions"} device={models.cleanup} run={run}
                  more={() => openSettings("models")}
                  choose={(to) => {
                    edit({ language: to });
                    setSwitched(undefined);
                    setPicking(false);
                  }} />
              )}
            </div>
          )}
          {way !== "exact" && (language.runsOn === "claude" || language.runsOn === "codex") && (
            <div className="field">
              <div>
                <strong>Thinking</strong>
                <small>Lower is faster.</small>
              </div>
              <div className="seg" role="group" aria-label="Thinking">
                {thinkingLevels.map(({ id, name }) => (
                  <button key={id} type="button" aria-pressed={language.thinking === id}
                    onClick={() => edit({ language: { ...language, thinking: id } })}>{name}</button>
                ))}
              </div>
            </div>
          )}
        </div>
      </section>

      <Confirm open={deleting} setOpen={setDeleting} title={`Delete ${draft.name}?`} action="Delete mode"
        confirm={() => {
          discard();
          run(send({ kind: "deleteMode", id: draft.id }));
          leave();
        }}>
        {info && info.apps.length > 0
          ? `Dictation in ${info.apps.map(appName).join(", ")} will use ${everyday.name} again.`
          : "Its name, instructions and models are forgotten."}
      </Confirm>
    </div>
  );
}

/** The apps that pick a mode. An app has one mode, so adding it here takes it from another. */
function ModeApps({ id, modes, everyday, run }: { id: number; modes: readonly ModeInfo[]; everyday: string; run: Run }) {
  const [app, setApp] = useState("");
  const [moved, setMoved] = useState<string>();
  const apps = modes.find(({ mode }) => mode.id === id)?.apps ?? [];
  const owner = modes.find((info) => info.mode.id !== id && info.apps.some((other) => appKey(other) === appKey(app)));
  return (
    <>
      {apps.length > 0 && (
        <ul className="mode-apps" aria-label="Apps that use this mode">
          {apps.map((name) => (
            <li key={name}>
              {appName(name)}
              <button type="button" aria-label={`Remove ${appName(name)}`} onClick={() => {
                run(send({ kind: "takeApp", app: name }));
                setMoved(`${appName(name)} uses ${everyday} again.`);
              }}><X size={13} aria-hidden="true" /></button>
            </li>
          ))}
        </ul>
      )}
      <form className="mode-app-add" onSubmit={(event) => {
        event.preventDefault();
        const name = app.trim();
        if (name === "") return;
        run(send({ kind: "giveApp", app: name, mode: id }));
        setMoved(owner ? `${appName(name)} moved here from ${owner.mode.name}. An app uses one mode.` : undefined);
        setApp("");
      }}>
        <AppPicker app={app} setApp={setApp} taken={apps} />
        <button type="submit" className="btn" disabled={app.trim() === ""}>Add</button>
      </form>
      <p className="mode-note" role="status">
        {owner ? `${appName(app.trim())} uses ${owner.mode.name} now. Adding it moves it here.`
          : moved ?? (apps.length === 0 ? "With no apps, you pick this mode while you talk." : "")}
      </p>
    </>
  );
}

/** A model this mode needs that is not downloaded. */
function MissingModel({ model, overview, run }: {
  model: { id: Pack; name: string; size: number };
  overview: Overview;
  run: Run;
}) {
  const { download, queued, failed } = overview.models;
  if (download?.pack === model.id) {
    return (
      <p className="mode-missing" role="status">
        Downloading {model.name}: {percent(download.done / Math.max(1, download.total))}
      </p>
    );
  }
  const waiting = queued.includes(model.id);
  return (
    <p className="mode-missing">
      <TriangleExclamationPoint size={14} aria-hidden="true" />
      <span>{failed?.pack === model.id ? `The download failed: ${failed.error}` : `${model.name} is not on this device yet.`}</span>
      <button type="button" className="btn" disabled={waiting} onClick={() => run(api.downloadModels(model.id))}>
        <Download size={14} aria-hidden="true" /> {waiting ? "Waiting…" : `Download ${fileSize(model.size)}`}
      </button>
    </p>
  );
}

const companies = { claude: "Anthropic", codex: "OpenAI", gemini: "Google" } as const;

/** Who reads the words. */
function Destination({ runsOn, elsewhere }: { runsOn: Runner; elsewhere: boolean }) {
  if (runsOn === "device" || (runsOn === "ollama" && !elsewhere)) {
    return <small className="dest"><Lock size={13} aria-hidden="true" /> Your words stay on this device.</small>;
  }
  return (
    <>
      <small className="dest">
        <Cloud size={13} aria-hidden="true" />
        Your words are sent to {runsOn === "ollama" ? "Ollama on another computer" : `${companies[runsOn]}, through your own account`}.
      </small>
      {runsOn === "gemini" && (
        <small>Gemini’s app, Antigravity, also keeps a copy of them on this computer. Monday cannot delete all of it.</small>
      )}
    </>
  );
}
