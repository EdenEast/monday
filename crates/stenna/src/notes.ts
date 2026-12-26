import type { LanguageModel, NotesSettings, Recipient } from "./bindings";

/** The runners that can write meeting notes. A phone has no command-line tools. */
export function notesRunners(mobile: boolean) {
  return mobile ? ["ollama" as const] : ["ollama" as const, "claude" as const, "codex" as const, "gemini" as const];
}

/** Notes are written automatically only by a local Ollama model, so nothing is sent without asking. */
export function canAutoWriteNotes(notes: NotesSettings) {
  return notesReady(notes.language, notes) && notesRecipient(notes.language, notes) === "thisDevice";
}

/** Whether `language` can write notes: Ollama needs a server address and a model, and Stenna's own models cannot. */
export function notesReady(language: LanguageModel | null, notes: NotesSettings): language is LanguageModel {
  if (language === null) return false;
  if (language.runsOn === "ollama") return notes.ollamaUrl !== null && language.model.trim() !== "";
  return language.runsOn !== "device";
}

/** Who reads the transcript when `language` writes the notes. */
export function notesRecipient(language: LanguageModel | null, notes: NotesSettings): Recipient {
  switch (language?.runsOn) {
    case "ollama": return notes.ollamaTo;
    case "claude": return "anthropic";
    case "codex": return "openAi";
    case "gemini": return "google";
    default: return "thisDevice";
  }
}
