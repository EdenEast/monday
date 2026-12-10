import type { Import } from "./bindings";
import { percent } from "./text";

export function isImportRunning(task: Import | null | undefined): boolean {
  return task !== null && task !== undefined &&
    (task.state.kind === "transcribing" || task.state.kind === "identifying" || task.state.kind === "cancelling");
}

export function importLabel(task: Import): string {
  switch (task.state.kind) {
    case "transcribing": return "Transcribing audio";
    case "identifying": return task.state.progress === null ? "Waiting to identify speakers" : "Identifying speakers";
    case "cancelling": return "Cancelling import…";
    case "ready": return "Meeting ready";
    case "failed": return "Import failed";
    case "cancelled": return "Import cancelled";
  }
}

function stageProgress(task: Import): number | undefined {
  const state = task.state;
  return state.kind === "transcribing" || state.kind === "identifying" ? state.progress ?? undefined : undefined;
}

function ImportProgress({ task }: { task: Import }) {
  if (!isImportRunning(task)) return null;
  const progress = stageProgress(task);
  return <progress className="import-progress" value={progress} max={1} aria-label={importLabel(task)} />;
}

type Actions = {
  task: Import;
  cancel: () => void;
  retry: () => void;
  choose: () => void;
  dismiss: () => void;
  openMeeting: (meeting: number) => void;
};

function ImportActions({ task, cancel, retry, choose, dismiss, openMeeting }: Actions) {
  const state = task.state;
  if (isImportRunning(task)) {
    return <button type="button" className="btn stop-outline" onClick={cancel} disabled={state.kind === "cancelling"}>
      {state.kind === "cancelling" ? "Cancelling…" : "Cancel import"}
    </button>;
  }
  return <>
    {state.kind === "ready" && <button type="button" className="btn primary" onClick={() => openMeeting(state.meeting)}>Open meeting</button>}
    {state.kind === "failed" && <>
      <button type="button" className="btn primary" onClick={retry}>Try again</button>
      <button type="button" className="btn" onClick={choose}>Choose another file</button>
    </>}
    <button type="button" className="btn ghost" onClick={dismiss}>Dismiss</button>
  </>;
}

/** Outside the responsive columns so progress survives navigation and a hidden sidebar. */
export function ImportStrip(actions: Actions) {
  const { task } = actions;
  const progress = stageProgress(task);
  return <section className="import-strip" aria-label="Meeting import">
    <div className="import-strip-info">
      <strong role="status">{importLabel(task)}{progress !== undefined && ` · ${percent(progress)}`}</strong>
      <span className="import-strip-name" title={task.name}>{task.name}</span>
      {task.state.kind === "failed" && <p className="import-strip-error" role="alert">{task.state.error}</p>}
      {task.state.kind === "cancelled" && <p className="import-strip-note">Your original audio file is unchanged.</p>}
      <ImportProgress task={task} />
    </div>
    <div className="import-actions">
      <ImportActions {...actions} />
    </div>
  </section>;
}
