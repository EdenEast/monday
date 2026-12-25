import { Check } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";
import type { CleanupModelInfo, LanguageModel, Runner } from "./bindings";
import { NotReady, checkHarnesses, keepsCopyNotice, readinessText, runnerName, runners, useHarnesses } from "./providers";

type Run = (request: Promise<unknown>) => void;
type Row = { id: string; name: string; tag?: string; disabled?: boolean };

/** One picker for what runs the model and which model: the first on the left, its models on the right. */
export function LanguagePicker({ language, follow, device, run, more, choose, runners: allowed, off }: {
  language: LanguageModel | null;
  /** The mode has instructions, so a model that only tidies will not do. */
  follow: boolean;
  device: readonly CleanupModelInfo[];
  run: Run;
  /** Opens the models to download. */
  more: () => void;
  choose: (language: LanguageModel) => void;
  /** What may run the model. Every runner when left out. */
  runners?: readonly Runner[];
  /** Offers "Off" first, which uses no model. */
  off?: () => void;
}) {
  const shown = allowed ? runners.filter(({ id }) => allowed.includes(id)) : runners;
  const [view, setView] = useState<Runner>(
    language && shown.some(({ id }) => id === language.runsOn) ? language.runsOn : shown[0]?.id ?? "device");
  const [query, setQuery] = useState("");
  const { list: known, checking, failed } = useHarnesses(true);
  const harness = known.find(({ id }) => id === view);
  const ollama = useOllamaModels(view === "ollama");
  const chosen = (model: string) => language !== null && language.runsOn === view && language.model === model;

  const rows: readonly Row[] = view === "device"
    ? device.filter(({ id, installed }) => installed || chosen(id)).map(({ id, name, followsInstructions }) => (
      follow && !followsInstructions ? { id, name, tag: "Only tidies", disabled: true } : { id, name }
    ))
    : view === "ollama" ? ollama.models.map((name) => ({ id: name, name }))
    : harness?.models.map(({ id, name }) => ({ id, name, tag: id === harness.suggested.model ? "Quick" : undefined })) ?? [];
  const typed = query.trim();
  const found = rows.filter(({ id, name }) => `${name} ${id}`.toLowerCase().includes(typed.toLowerCase()));
  // A model its runner does not list can be typed.
  const canType = typed !== "" && !rows.some(({ id, name }) => id === typed || name === typed);
  const pick = (model: string) => choose({
    runsOn: view,
    model,
    thinking: harness?.hasThinking
      ? (language?.runsOn === view ? language.thinking : null) ?? harness.suggested.thinking
      : null,
  });

  return (
    <div className="picker" role="group" aria-label="Choose a language model">
      <div className="rail" role="group" aria-label="Runs on">
        {off && <button type="button" aria-pressed={language === null} onClick={off}>Off</button>}
        {shown.map(({ id, name }) => {
          const readiness = known.find((other) => other.id === id)?.readiness;
          return (
            <button key={id} type="button" aria-pressed={view === id} onClick={() => { setView(id); setQuery(""); }}>
              {name}
              {readiness && readiness.kind !== "ready" && <small>{readinessText(readiness)}</small>}
            </button>
          );
        })}
      </div>
      <div className="picker-models">
        {view !== "device" && view !== "ollama" && !harness ? (
          failed === null
            ? <p className="mode-note" role="status">Looking for {runnerName(view)}…</p>
            : (
              <div className="notready">
                <p>{failed}</p>
                <button type="button" className="btn" disabled={checking} onClick={checkHarnesses}>Check again</button>
              </div>
            )
        ) : harness && harness.readiness.kind !== "ready" ? (
          <NotReady harness={harness} run={run} />
        ) : (
          <>
            {view !== "device" && (
              <input aria-label="Search models" placeholder="Search or type a model" value={query}
                onChange={({ currentTarget }) => setQuery(currentTarget.value)} />
            )}
            <ul aria-label="Models">
              {found.map(({ id, name, tag, disabled }) => (
                <li key={id}>
                  <button type="button" aria-pressed={chosen(id)} disabled={disabled} onClick={() => pick(id)}>
                    <span>{name}</span>
                    {tag && <small>{tag}</small>}
                    {chosen(id) && <Check size={15} aria-hidden="true" />}
                  </button>
                </li>
              ))}
              {canType && <li><button type="button" onClick={() => pick(typed)}><span>Use “{typed}”</span></button></li>}
              {view === "device" && (
                <li><button type="button" className="more" onClick={more}><span>Get more models…</span></button></li>
              )}
            </ul>
            {view === "ollama" && ollama.state !== null && <p className="mode-note" role="status">{ollama.state}</p>}
            {harness?.keepsCopy && (
              <p className="mode-note">{keepsCopyNotice("each text")}</p>
            )}
          </>
        )}
      </div>
    </div>
  );
}

function useOllamaModels(wanted: boolean) {
  const [found, setFound] = useState<{ models: string[]; state: string | null }>({ models: [], state: null });
  useEffect(() => {
    if (!wanted) return;
    let current = true;
    setFound({ models: [], state: "Asking Ollama…" });
    api.ollamaModels().then(
      (models) => { if (current) setFound({ models, state: models.length === 0 ? "Ollama has no models yet." : null }); },
      (error: unknown) => {
        if (current) setFound({ models: [], state: `${String(error)} The address is in Settings → Providers.` });
      },
    );
    return () => { current = false; };
  }, [wanted]);
  return found;
}
