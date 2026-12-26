// The commands that can write for a dictation mode. Looking at them starts
// each one, so it happens only once a screen that needs them is open, and
// every screen shares the answer.
import { RefreshCw } from "lucide-react";
import { useEffect, useSyncExternalStore } from "react";
import { api } from "./api";
import type { CleanupModelInfo, HarnessView, LanguageModel, Readiness, Runner } from "./bindings";

type Run = (request: Promise<unknown>) => void;

type Harnesses = { list: readonly HarnessView[]; checking: boolean; failed: string | null };

let harnesses: Harnesses = { list: [], checking: false, failed: null };
/** A sign-in was opened, so look again when the person comes back. */
let signingIn = false;
const watchers = new Set<() => void>();

function set(next: Partial<Harnesses>) {
  harnesses = { ...harnesses, ...next };
  for (const watcher of watchers) watcher();
}

export function checkHarnesses() {
  if (harnesses.checking) return;
  set({ checking: true, failed: null });
  api.harnesses().then(
    (list) => set({ list, checking: false }),
    (error: unknown) => set({ checking: false, failed: String(error) }),
  );
}

window.addEventListener("focus", () => {
  if (!signingIn) return;
  signingIn = false;
  checkHarnesses();
});

function signIn(runner: Runner) {
  signingIn = true;
  return api.signIn(runner);
}

/** What is known of the commands. Looks at them the first time `needed` is true. */
export function useHarnesses(needed: boolean): Harnesses {
  const known = useSyncExternalStore(
    (changed) => {
      watchers.add(changed);
      return () => watchers.delete(changed);
    },
    () => harnesses,
  );
  useEffect(() => {
    if (needed && harnesses.list.length === 0 && harnesses.failed === null) checkHarnesses();
  }, [needed]);
  return known;
}

/** In the order the pickers show them. */
export const runners: readonly { id: Runner; name: string }[] = [
  { id: "device", name: "This device" },
  { id: "ollama", name: "Ollama" },
  { id: "claude", name: "Claude" },
  { id: "codex", name: "Codex" },
  { id: "gemini", name: "Gemini" },
];

export const runnerName = (id: Runner) => runners.find((runner) => runner.id === id)?.name ?? id;

/** The commands that sign in with the person's own account: who gets the text, and whether the command keeps a copy. */
export const accounts = {
  claude: { company: "Anthropic", keepsCopy: false },
  codex: { company: "OpenAI", keepsCopy: false },
  gemini: { company: "Google", keepsCopy: true },
} as const satisfies Partial<Record<Runner, { company: string; keepsCopy: boolean }>>;

export type Account = keyof typeof accounts;

export const isAccount = (id: string): id is Account => id in accounts;

/** What every screen says about a command that keeps a copy of `what`, such as "the transcript". */
export const keepsCopyNotice = (what: string) => `Antigravity keeps a copy of ${what} on this computer. Stenna cannot delete all of it.`;

/** "S1-mini", or "Claude Haiku 5.5 (Claude)". A model not looked up yet goes by its id. */
export function languageName({ runsOn, model }: LanguageModel, device: readonly CleanupModelInfo[], known: readonly HarnessView[]) {
  if (runsOn === "device") return device.find(({ id }) => id === model)?.name ?? model;
  const name = known.find(({ id }) => id === runsOn)?.models.find(({ id }) => id === model)?.name ?? model;
  return name === "" ? `${runnerName(runsOn)}’s own choice` : `${name} (${runnerName(runsOn)})`;
}

/** Whether a command can be used, in a few words. */
export function readinessText(readiness: Readiness): string {
  switch (readiness.kind) {
    case "ready": return "Ready";
    case "signedOut": return "Not signed in";
    case "notInstalled": return "Not installed";
    case "unknown": return "Could not check";
  }
}

/** Why a command is not ready, and the way to fix it. */
export function NotReady({ harness, run }: { harness: HarnessView; run: Run }) {
  const { name, program, readiness } = harness;
  const { checking } = useHarnesses(false);
  return (
    <div className="notready">
      <p>
        {readiness.kind === "signedOut" ? `Stenna uses your own ${name} account. Sign in once, and its models show here.`
          : readiness.kind === "notInstalled" ? <>Stenna runs the <code>{program}</code> command, and cannot find it. Install it, then check again.</>
          : readiness.kind === "unknown" ? readiness.why
          : "Ready."}
      </p>
      <div className="field-ctl">
        {readiness.kind === "signedOut" && (
          <button type="button" className="btn primary" onClick={() => run(signIn(harness.id))}>Sign in to {name}</button>
        )}
        <button type="button" className="btn" disabled={checking} onClick={checkHarnesses}>
          <RefreshCw size={14} aria-hidden="true" /> {checking ? "Checking…" : "Check again"}
        </button>
      </div>
    </div>
  );
}
