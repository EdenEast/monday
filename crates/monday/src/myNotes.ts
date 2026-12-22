// What a person types about a meeting. The text box owns it while it is open,
// so this only keeps the newest text and stores it, one write at a time.
import { api } from "./api";

/** The newest text of each meeting typed in since Monday opened. A loaded meeting may be older. */
const typed = new Map<number, string>();
const stored = new Map<number, string>();
const storing = new Map<number, Promise<void>>();

export const typedNotes = (meeting: number) => typed.get(meeting);

export function typeNotes(meeting: number, text: string) {
  typed.set(meeting, text);
}

async function write(meeting: number) {
  for (let text = typed.get(meeting); text !== undefined && text !== stored.get(meeting); text = typed.get(meeting)) {
    await api.saveMyNotes(meeting, text);
    stored.set(meeting, text);
  }
}

/** Stores the newest text. Safe to call again at any time: a failed write is tried again by the next call. */
export function storeNotes(meeting: number): Promise<void> {
  const running = storing.get(meeting);
  if (running) return running;
  const run = write(meeting).finally(() => storing.delete(meeting));
  storing.set(meeting, run);
  return run;
}

const told = new Map<number, string | undefined>();

/**
 * Stores the newest text as the person leaves the box. If it changed since
 * last time, the meeting's Obsidian note follows: not at every pause in typing.
 */
export async function leaveNotes(meeting: number): Promise<void> {
  await storeNotes(meeting);
  const text = stored.get(meeting);
  if (told.get(meeting) === text) return;
  told.set(meeting, text);
  await api.myNotesTyped(meeting);
}

/** Flushes all edited meeting notes before the window is destroyed (#21). Returns true only if every write succeeded. */
export async function flushNotes(): Promise<boolean> {
  const results = await Promise.allSettled([...typed.keys()].map((meeting) => leaveNotes(meeting)));
  return results.every((result) => result.status === "fulfilled");
}

const draftKey = "monday.draft.v1";

/** A meeting being prepared. It lives on this device until a recording starts. */
export type Draft = { title: string; notes: string };

export function loadDraft(): Draft {
  try {
    const saved = JSON.parse(localStorage.getItem(draftKey) ?? "null") as Partial<Draft> | null;
    return { title: String(saved?.title ?? ""), notes: String(saved?.notes ?? "") };
  } catch {
    return { title: "", notes: "" };
  }
}

export function saveDraft(draft: Draft) {
  try {
    if (draft.title.trim() || draft.notes.trim()) localStorage.setItem(draftKey, JSON.stringify(draft));
    else localStorage.removeItem(draftKey);
  } catch {
    // The text stays on screen. It only would not survive a restart.
  }
}

/** Gives the prepared title and notes to a recording that started. The draft goes once they are stored. */
export async function giveDraftTo(meeting: number) {
  const { title, notes } = loadDraft();
  if (!title.trim() && !notes.trim()) return;
  if (notes.trim()) typeNotes(meeting, notes);
  // A title that came with the recording, such as a calendar event's, wins.
  if (title.trim() && (await api.detail(meeting))?.givenTitle == null) await api.renameMeeting(meeting, title.trim());
  await storeNotes(meeting);
  saveDraft({ title: "", notes: "" });
}
