import type { LineVoice, MeetingItem, MeetingState, Models, Processing, Recipient, Redoing, Speaker, SpeechModel, Term } from "./bindings";

/** Durations always read `h:mm:ss` (e.g. `0:15:03`), so they never look like a clock time. */
export function clock(ms: number) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return `${h}:${two(m)}:${two(s)}`;
}

/** Short duration for brief clips like speaker examples ("0:02 of 0:04"). */
export function shortClock(ms: number) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

/** Human-friendly duration like "48 min" or "1 hr 12 min". */
export function durationLabel(ms: number) {
  const totalMin = Math.round(ms / 60_000);
  if (totalMin < 1) return "< 1 min";
  const hrs = Math.floor(totalMin / 60);
  const mins = totalMin % 60;
  if (hrs === 0) return `${totalMin} min`;
  return mins === 0 ? `${hrs} hr` : `${hrs} hr ${mins} min`;
}

const thisYear = new Intl.DateTimeFormat(undefined, { weekday: "short", month: "short", day: "numeric" });
const otherYear = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", year: "numeric" });
const weekdayOnly = new Intl.DateTimeFormat(undefined, { weekday: "long" });
const timeOfDay = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

function startOfDay(date: Date) {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

export type DateBucket = "Today" | "Yesterday" | "Previous 7 days" | "Earlier";

/** Groups a meeting timestamp into calm sidebar headings. Days count back from today, not by calendar week. */
export function dateGroup(ms: number, now = Date.now()): DateBucket {
  const todayStart = startOfDay(new Date(now));
  const targetStart = startOfDay(new Date(ms));
  const daysAgo = Math.round((todayStart - targetStart) / 86_400_000);
  if (daysAgo <= 0) return "Today";
  if (daysAgo === 1) return "Yesterday";
  if (daysAgo < 7) return "Previous 7 days";
  return "Earlier";
}

/** In the person's own time zone. */
export function day(ms: number) {
  const date = new Date(ms);
  return (date.getFullYear() === new Date().getFullYear() ? thisYear : otherYear).format(date);
}

export function time(ms: number) {
  return timeOfDay.format(new Date(ms));
}

/** The day alone: "Today", "Yesterday", "Tuesday", or "Mar 3". */
export function relativeDay(ms: number, now = Date.now()) {
  const bucket = dateGroup(ms, now);
  if (bucket === "Today" || bucket === "Yesterday") return bucket;
  if (bucket === "Previous 7 days") return weekdayOnly.format(new Date(ms));
  return day(ms);
}

/** Compact timestamp for rows under a date heading ("10:02", "Tuesday", or "Mar 3"). */
export function listWhen(ms: number, now = Date.now()) {
  const bucket = dateGroup(ms, now);
  return bucket === "Today" || bucket === "Yesterday" ? time(ms) : relativeDay(ms, now);
}

/** Header timestamp ("Today at 10:02", "Yesterday at 4:15 PM", or date + time). */
export function meetingDateTime(ms: number, now = Date.now()) {
  const bucket = dateGroup(ms, now);
  if (bucket === "Today") return `Today at ${time(ms)}`;
  if (bucket === "Yesterday") return `Yesterday at ${time(ms)}`;
  return `${day(ms)} at ${time(ms)}`;
}

export function percent(fraction: number) {
  return `${Math.round(fraction * 100)}%`;
}

/** A file size: "670 MB", or "1.4 GB" from a gigabyte up. */
export function fileSize(bytes: number) {
  const megabytes = Math.round(bytes / 1_000_000);
  return megabytes < 1000 ? `${megabytes} MB` : `${(bytes / 1_000_000_000).toFixed(1)} GB`;
}

/** The name a voice is shown under. The microphone's "Me" reads as "You". */
export function displayName(name: string) {
  return name === "Me" ? "You" : name;
}

/** Plain-English speaker list ("You, Priya and Jonas"). */
export function speakerSummary(names: readonly string[], isLive = false) {
  const clean = names.map(displayName);
  if (clean.length === 0) return isLive ? "Waiting for voices" : "No speakers";
  if (isLive) {
    const hasMe = clean.includes("You");
    const others = clean.length - (hasMe ? 1 : 0);
    if (hasMe && others === 0) return "You so far";
    if (hasMe) return `You and ${others} ${others === 1 ? "other" : "others"} so far`;
    return `${clean.length} ${clean.length === 1 ? "speaker" : "speakers"} so far`;
  }
  if (clean.length === 1) return clean[0];
  if (clean.length === 2) return `${clean[0]} and ${clean[1]}`;
  if (clean.length <= 4) return `${clean.slice(0, -1).join(", ")} and ${clean[clean.length - 1]}`;
  return `${clean.slice(0, 3).join(", ")} and ${clean.length - 3} more`;
}

/** Where a meeting is, unless it is simply ready. A ready meeting may be having part of its processing done again. */
export function stateLabel(meeting: MeetingItem, processing: readonly Processing[], redoing: readonly Redoing[] = []) {
  const again = redoing.find((r) => r.meeting === meeting.id);
  const labels: Record<MeetingState["kind"], string | undefined> = {
    recording: "Recording",
    interrupted: "Interrupted",
    processing: `Processing ${percent(processing.find((p) => p.meeting === meeting.id)?.progress ?? 0)}`,
    ready: again && `${again.redo === "transcript" ? "Transcribing again" : "Detecting speakers"} ${percent(again.progress)}`,
    failed: "Processing failed",
  };
  return labels[meeting.state.kind];
}

/** An app's name to read: "slack.exe" is "Slack", and "OUTLOOK.EXE" is "Outlook". */
export function appName(app: string) {
  const name = app.replace(/\.(exe|desktop)$/i, "");
  if (name === app && name !== name.toLowerCase()) return name;
  const oneCase = name === name.toLowerCase() || name === name.toUpperCase();
  return oneCase ? name.charAt(0).toUpperCase() + name.slice(1).toLowerCase() : name;
}

/** Where words go to be written, so leaving this device is never a surprise. */
export function sentTo(to: Recipient): string {
  return to === "thisDevice" ? "On this device" : `Sent to ${recipientName(to)}`;
}

/** Who receives text sent away: "Anthropic", or "Ollama on another computer". */
export function recipientName(to: Exclude<Recipient, "thisDevice">): string {
  switch (to) {
    case "anotherComputer": return "Ollama on another computer";
    case "anthropic": return "Anthropic";
    case "openAi": return "OpenAI";
    case "google": return "Google";
  }
}

/** A speech model's name, or its id if this build does not list it. */
export function speechName(models: Models, id: SpeechModel): string {
  return models.speech.find((model) => model.id === id)?.name ?? id;
}

/** The speech model in use. */
export function speechModel(models: Models) {
  const found = models.speech.find((model) => model.id === models.inUse);
  if (!found) throw new Error(`unknown speech model ${models.inUse}`);
  return found;
}

/** Same key, same voice. */
export function voiceKey(voice: LineVoice) {
  return voice.kind === "me" ? "me" : `speaker-${voice.speaker ?? "unknown"}`;
}

/** CSS colour token for a speaker in Ledger: `--sp0` is You, `--sp1`..`--sp5` for remote speakers, `--unk` for Others. */
export function speakerColor(voice: LineVoice, speakers: readonly Speaker[]) {
  if (voice.kind === "me") return "var(--sp0)";
  if (voice.speaker === null) return "var(--unk)";
  const index = speakers.findIndex(({ id }) => id === voice.speaker);
  if (index < 0) return "var(--unk)";
  // Remote speakers start at sp1 and wrap through sp1..sp5, sp0 if more than 6 total speakers.
  const slot = (index + 1) % 6;
  return `var(--sp${slot})`;
}

export function speakerColorById(speakerId: number, speakers: readonly Speaker[]) {
  const index = speakers.findIndex(({ id }) => id === speakerId);
  if (index < 0) return "var(--unk)";
  return `var(--sp${(index + 1) % 6})`;
}

/** CSS colour token for a known speaker's name, or `undefined` for unknown speakers so text stays neutral. */
export function speakerNameColor(voice: LineVoice, speakers: readonly Speaker[]): string | undefined {
  const color = speakerColor(voice, speakers);
  return color === "var(--unk)" ? undefined : color;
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

/** Whether this is a Mac, which has other keys and its own words for them. */
export const isMac = /Mac/.test(navigator.platform);

/** Opens a link while editing. */
export const linkClick = isMac ? "⌘-click" : "Ctrl+Click";

/** Compact display for keyboard shortcuts ("Ctrl+Alt+R" -> "Ctrl Alt R"). */
export function shortKeys(keys: string) {
  return keyLabel(keys).replace(/\+/g, " ").replace(/Shift/g, "⇧");
}

/**
 * A shortcut as Windows people write it: the Windows key, stored as
 * "Super", is called Win and comes first, as in "Win+Alt+V". On a Mac it is
 * symbols in Apple's order, as in "⌥⌘V".
 */
export function keyLabel(keys: string) {
  const parts = keys.split("+");
  if (isMac) {
    const symbols = macModifiers.filter(([name]) => parts.includes(name)).map(([, symbol]) => symbol);
    return symbols.join("") + parts.filter((part) => !macModifiers.some(([name]) => name === part)).join("+");
  }
  const win = parts.includes("Super");
  return [...(win ? ["Win"] : []), ...parts.filter((part) => part !== "Super")].join("+");
}

const macModifiers = [["Ctrl", "⌃"], ["Alt", "⌥"], ["Shift", "⇧"], ["Super", "⌘"]] as const;

const wordChar = String.raw`[\p{L}\p{N}]`;

/**
 * Matches the search's terms as the store does: a phrase's words in order,
 * and the last word as a prefix if the term is one. `undefined` without terms.
 */
export function termPattern(terms: readonly Term[]): RegExp | undefined {
  if (!terms.length) return undefined;
  // Longer terms first, so a phrase wins over its first word.
  const alternatives = [...terms]
    .sort((a, b) => b.words.length - a.words.length)
    .map(({ words, prefix }) =>
      words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, String.raw`\$&`)).join(String.raw`[^\p{L}\p{N}]+`)
      + (prefix ? `${wordChar}*` : `(?!${wordChar})`));
  return new RegExp(`(?<!${wordChar})(${alternatives.join("|")})`, "giu");
}

/** Marks the search's terms in `text`. */
export function Highlight({ text, terms }: { text: string; terms: readonly Term[] }) {
  const pattern = termPattern(terms);
  if (!pattern) return text;
  // The captured matches land at odd positions.
  return text.split(pattern).map((part, n) => (n % 2 ? <mark key={n}>{part}</mark> : part));
}

/** A search snippet. The store wraps each match in `[` and `]`. */
export function Snippet({ text }: { text: string }) {
  return text.split(/\[([^\]]*)\]/).map((part, n) => (n % 2 ? <mark key={n}>{part}</mark> : part));
}
