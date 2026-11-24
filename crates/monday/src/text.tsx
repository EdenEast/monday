import type { LineVoice, MeetingItem, MeetingState, Processing, Speaker } from "./bindings";

/** `mm:ss`, or `h:mm:ss` past an hour. */
export function clock(ms: number) {
  const seconds = Math.floor(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

const thisYear = new Intl.DateTimeFormat(undefined, { weekday: "short", month: "short", day: "numeric" });
const otherYear = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });
const timeOfDay = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

/** In the person's own time zone. */
export function day(ms: number) {
  const date = new Date(ms);
  return (date.getFullYear() === new Date().getFullYear() ? thisYear : otherYear).format(date);
}

export function time(ms: number) {
  return timeOfDay.format(new Date(ms));
}

export function percent(fraction: number) {
  return `${Math.round(fraction * 100)}%`;
}

/** Where a meeting is, unless it is simply ready. */
export function stateLabel(meeting: MeetingItem, processing: readonly Processing[]) {
  const labels: Record<MeetingState["kind"], string | undefined> = {
    recording: "Recording",
    interrupted: "Interrupted",
    processing: `Processing ${percent(processing.find((p) => p.meeting === meeting.id)?.progress ?? 0)}`,
    ready: undefined,
    failed: "Processing failed",
  };
  return labels[meeting.state.kind];
}

/** Same key, same voice. */
export function voiceKey(voice: LineVoice) {
  return voice.kind === "me" ? "me" : `speaker-${voice.speaker ?? "unknown"}`;
}

const tones = ["lilac", "sand", "sky", "rose", "olive"];

export function tone(voice: LineVoice, speakers: readonly Speaker[]) {
  if (voice.kind === "me") return "mint";
  const index = speakers.findIndex(({ id }) => id === voice.speaker);
  return index < 0 ? "plain" : tones[index % tones.length];
}

/** "PN" for "Priya Nair", "S1" for "Speaker 1", "ME" for "Me". */
export function initials(name: string) {
  const words = name.split(/\s+/).filter(Boolean);
  const letters = words.length > 1 ? words.slice(0, 2).map((word) => word[0]).join("") : name.slice(0, 2);
  return letters.toUpperCase();
}

/** Marks words that start with a word of `query`, as the search matches them. */
export function Highlight({ text, query }: { text: string; query: string }) {
  const words = query.match(/[\p{L}\p{N}']+/gu)?.filter((word) => /[\p{L}\p{N}]/u.test(word));
  if (!words?.length) return text;
  const pattern = new RegExp(`(?<![\\p{L}\\p{N}])((?:${words.join("|")})[\\p{L}\\p{N}']*)`, "giu");
  // The captured matches land at odd positions.
  return text.split(pattern).map((part, n) => (n % 2 ? <mark key={n}>{part}</mark> : part));
}
