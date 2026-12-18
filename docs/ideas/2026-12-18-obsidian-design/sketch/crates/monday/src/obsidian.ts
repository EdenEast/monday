// SKETCH OF CHANGES to the page (api.ts, bindings.ts via ts-rs, Calendar.tsx,
// MeetingPane.tsx, SettingsDialog.tsx). The page passes ids only (D21).

import { invoke } from "@tauri-apps/api/core";

// ---- api.ts ----
export const prepObsidianNote = (eventId: string) =>
  invoke<void>("prep_obsidian_note", { eventId });
export const sendToObsidian = (meeting: number) =>
  invoke<void>("send_to_obsidian", { meeting });
export const obsidianTemplates = () => invoke<string[]>("obsidian_templates");

// ---- bindings.ts (generated) ----
export type NoteLink =
  | { kind: "sent"; vault: string; path: string }
  | { kind: "waiting"; vault: string; path: string; reason: string };

export interface ObsidianSettings {
  vault: string; // "" = active vault
  folder: string;
  name: string; // tokens {date} {time} {title}
  template: string | null;
  createOnRecord: boolean;
}

// CalendarListing changes shape:
//   eventMeetings: Record<string, number[]>   (was Record<string, number>)
//   eventNotes:    Record<string, string>     (event id → note path)
// calendarModel.resolveEvents: use eventMeetings[id] (all recordings) before
// the title+overlap fallback.

// ---- Calendar.tsx: per event in today's schedule ----
//   eventNotes[id] ? <Button onClick={() => prepObsidianNote(id)}>Open note</Button>
//                  : <Button onClick={() => prepObsidianNote(id)}>Prep note</Button>
//   (same command: prep is idempotent and opens an existing note)

// ---- MeetingPane.tsx: header actions ----
//   <Button onClick={() => sendToObsidian(meeting.id)}>Send to Obsidian</Button>
//   detail.obsidian?.kind === "waiting" → quiet status line:
//     "Waiting for Obsidian: {reason}"   (no banner; brief: no window pops up)
//   detail.obsidian?.kind === "sent"    → "In Obsidian: {path}"
