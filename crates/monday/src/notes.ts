import type { NotesChoice, NotesSettings } from "./bindings";
import { accounts, isAccount } from "./providers";

/** The providers that can write notes, in the order the pickers show them. A phone has only Ollama. */
export function notesProviders(mobile: boolean): Exclude<NotesChoice, "off">[] {
  return mobile ? ["ollama"] : ["ollama", "claude", "codex", "gemini"];
}

/** Notes are written automatically only by a local Ollama model, so nothing is sent without asking. */
export function canAutoWriteNotes(notes: NotesSettings) {
  return notes.choice === "ollama" && notes.ollamaUrl !== null && notes.ollamaModel !== null && notes.recipient === null;
}

/** Whether `choice` is ready to write notes (Ollama needs a server URL and model). */
export function providerReady(choice: NotesChoice, notes: NotesSettings) {
  return choice !== "off" && (choice !== "ollama" || (notes.ollamaUrl !== null && notes.ollamaModel !== null));
}

/** Whether notes can be written with the default provider. */
export function notesConfigured(notes: NotesSettings) {
  return providerReady(notes.choice, notes);
}

/** Who receives the transcript for `choice`, or `null` when it stays on this device. */
export function providerRecipient(choice: NotesChoice, notes: NotesSettings): string | null {
  if (isAccount(choice)) return accounts[choice].company;
  if (choice === "ollama") {
    if (notes.choice === "ollama") return notes.recipient;
    if (notes.ollamaUrl === null) return null;
    try {
      const { hostname } = new URL(notes.ollamaUrl);
      const local = hostname === "localhost" || hostname === "127.0.0.1" || hostname === "::1" || hostname === "[::1]";
      return local ? null : "another computer";
    } catch {
      return null;
    }
  }
  return null;
}

/** Whether the command behind `choice` keeps its own copy of the transcript. */
export function providerKeepsCopy(choice: NotesChoice) {
  return isAccount(choice) && accounts[choice].keepsCopy;
}

const providerNames: Record<NotesChoice, string> = { off: "Off", ollama: "Ollama", claude: "Claude", codex: "Codex", gemini: "Gemini" };

export function providerName(choice: NotesChoice) {
  return providerNames[choice];
}
