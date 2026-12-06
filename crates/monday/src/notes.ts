import type { NotesChoice, NotesSettings } from "./bindings";

/** Notes are written automatically only by a local Ollama model, so nothing is sent without asking. */
export function canAutoWriteNotes(notes: NotesSettings) {
  return notes.choice === "ollama" && notes.ollamaUrl !== null && notes.ollamaModel !== null && notes.recipient === null;
}

/** Whether notes can be written at all: a provider is chosen, and Ollama has an address and a model. */
export function notesConfigured(notes: NotesSettings) {
  return notes.choice !== "off" && (notes.choice !== "ollama" || (notes.ollamaUrl !== null && notes.ollamaModel !== null));
}

const providerNames: Record<NotesChoice, string> = { off: "Off", ollama: "Ollama", claude: "Claude", codex: "Codex" };

export function providerName(choice: NotesChoice) {
  return providerNames[choice];
}
