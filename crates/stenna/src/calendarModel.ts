import type { CalendarEvent, MeetingItem, Recording } from "./bindings";
import { clock, time } from "./text";

export type CalendarViewMode = "day" | "week" | "month";
export type EventStatus = "recording" | "recorded" | "now" | "ended" | "upcoming";

export type ResolvedEvent = CalendarEvent & {
  dateIso: string;
  startLabel: string;
  endLabel: string;
  durationLabel: string;
  status: EventStatus;
  linkedMeeting: MeetingItem | null;
  /** Path of the event's Obsidian note, if Stenna made one. */
  notePath: string | null;
};

const dowShortFmt = new Intl.DateTimeFormat(undefined, { weekday: "short" });
const dayShortFmt = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "long" });
const dayLongFmt = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });
const dayFullFmt = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
const dayCompactFmt = new Intl.DateTimeFormat(undefined, { weekday: "short", day: "numeric", month: "short", year: "numeric" });
const monthShortDayFmt = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const monthHeadingFmt = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" });
const weekRangeFmt = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });

/** Returns whether the user's locale starts weeks on Sunday (`0`) or Monday (`1`). Falls back to Monday. */
export function detectWeekStart(): 0 | 1 {
  try {
    const lang = navigator.language;
    if (lang && typeof Intl !== "undefined" && "Locale" in Intl) {
      const loc = new Intl.Locale(lang) as Intl.Locale & {
        getWeekInfo?: () => { firstDay: number };
        weekInfo?: { firstDay: number };
      };
      const info = loc.getWeekInfo ? loc.getWeekInfo() : loc.weekInfo;
      if (info && info.firstDay === 7) return 0;
    }
  } catch {
    // Fall back to Monday.
  }
  return 1;
}

export function dowHeaders(weekStart: 0 | 1): string[] {
  // 2024-01-07 is a Sunday.
  return Array.from({ length: 7 }, (_, i) => dowShortFmt.format(new Date(2024, 0, 7 + ((weekStart + i) % 7))));
}

export function toLocalIso(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function parseIso(iso: string): Date {
  const [y, m, d] = iso.split("-").map(Number);
  return new Date(y, m - 1, d);
}

export function isoFromDate(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function addDays(iso: string, n: number): string {
  const d = parseIso(iso);
  d.setDate(d.getDate() + n);
  return isoFromDate(d);
}

export function addMonths(iso: string, n: number): string {
  const d = parseIso(iso);
  const day = d.getDate();
  d.setDate(1);
  d.setMonth(d.getMonth() + n);
  const max = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  d.setDate(Math.min(day, max));
  return isoFromDate(d);
}

export function startOfWeek(iso: string, weekStart: 0 | 1): string {
  const d = parseIso(iso);
  const offset = (d.getDay() - weekStart + 7) % 7;
  d.setDate(d.getDate() - offset);
  return isoFromDate(d);
}

export function isWeekendIso(iso: string): boolean {
  const dow = parseIso(iso).getDay();
  return dow === 0 || dow === 6;
}

export function dayStartMs(iso: string): number {
  return parseIso(iso).getTime();
}

export function dayEndMs(iso: string): number {
  return parseIso(addDays(iso, 1)).getTime();
}

export function monthGridBounds(iso: string, weekStart: 0 | 1): { start: string; end: string; weeks: number; year: number; month: number } {
  const d = parseIso(iso);
  const year = d.getFullYear();
  const month = d.getMonth();
  const firstIso = isoFromDate(new Date(year, month, 1));
  const start = startOfWeek(firstIso, weekStart);
  const daysInMonth = new Date(year, month + 1, 0).getDate();
  const leading = (parseIso(firstIso).getDay() - weekStart + 7) % 7;
  const weeks = Math.ceil((leading + daysInMonth) / 7);
  const end = addDays(start, weeks * 7 - 1);
  return { start, end, weeks, year, month };
}

export function visibleDateBounds(view: CalendarViewMode, focusDate: string, weekStart: 0 | 1): { start: string; end: string } {
  if (view === "day") return { start: focusDate, end: focusDate };
  if (view === "week") {
    const start = startOfWeek(focusDate, weekStart);
    return { start, end: addDays(start, 6) };
  }
  const { start, end } = monthGridBounds(focusDate, weekStart);
  return { start, end };
}

export function dateInVisibleRange(iso: string, view: CalendarViewMode, focusDate: string, weekStart: 0 | 1): boolean {
  if (!iso) return false;
  const { start, end } = visibleDateBounds(view, focusDate, weekStart);
  return iso >= start && iso <= end;
}

export function eventOverlapsDay(ev: Pick<CalendarEvent, "startMs" | "endMs">, iso: string): boolean {
  return ev.startMs < dayEndMs(iso) && ev.endMs > dayStartMs(iso);
}

export function eventInVisibleRange(
  ev: Pick<CalendarEvent, "startMs" | "endMs">,
  view: CalendarViewMode,
  focusDate: string,
  weekStart: 0 | 1,
): boolean {
  const { start, end } = visibleDateBounds(view, focusDate, weekStart);
  return ev.startMs < dayEndMs(end) && ev.endMs > dayStartMs(start);
}

/** Indexes each event under every local calendar day it overlaps (including overnight events). */
export function groupEventsByDate(events: readonly ResolvedEvent[]): Map<string, ResolvedEvent[]> {
  const map = new Map<string, ResolvedEvent[]>();
  for (const ev of events) {
    let iso = ev.dateIso;
    let guard = 0;
    while (dayStartMs(iso) < ev.endMs && guard < 366) {
      const list = map.get(iso);
      if (list) list.push(ev);
      else map.set(iso, [ev]);
      iso = addDays(iso, 1);
      guard += 1;
    }
  }
  return map;
}

export function fmtClock(ms: number): string {
  return time(ms);
}

export function fmtDurationHms(ms: number): string {
  return clock(ms);
}

export function fmtDayShort(iso: string): string {
  return dayShortFmt.format(parseIso(iso));
}

export function fmtDayLong(iso: string): string {
  return dayLongFmt.format(parseIso(iso));
}

export function fmtDayFull(iso: string): string {
  return dayFullFmt.format(parseIso(iso));
}

export function fmtDayCompact(iso: string): string {
  return dayCompactFmt.format(parseIso(iso));
}

export function fmtMonthShortDay(iso: string): string {
  return monthShortDayFmt.format(parseIso(iso));
}

export function fmtWeekRange(iso: string, weekStart: 0 | 1): string {
  const first = parseIso(startOfWeek(iso, weekStart));
  const last = parseIso(addDays(isoFromDate(first), 6));
  return weekRangeFmt.formatRange(first, last);
}

export function fmtMonthHeading(iso: string): string {
  return monthHeadingFmt.format(parseIso(iso));
}

export function fmtRelativeUpdated(updatedAtMs: number | null, nowMs: number): string {
  if (updatedAtMs === null) return "Not loaded yet";
  const diffMin = Math.floor(Math.max(0, nowMs - updatedAtMs) / 60_000);
  if (diffMin < 1) return "Updated just now";
  if (diffMin === 1) return "Updated 1 min ago";
  if (diffMin < 60) return `Updated ${diffMin} min ago`;
  const diffHr = Math.floor(diffMin / 60);
  return diffHr === 1 ? "Updated 1 hr ago" : `Updated ${diffHr} hr ago`;
}

export function statusWord(status: EventStatus): string {
  if (status === "recording") return "Recording";
  if (status === "recorded") return "Recorded";
  if (status === "now") return "Now";
  if (status === "ended") return "Ended";
  return "Upcoming";
}

function overlapMs(aStart: number, aEnd: number, bStart: number, bEnd: number): number {
  return Math.max(0, Math.min(aEnd, bEnd) - Math.max(aStart, bStart));
}

/**
 * Resolves raw backend calendar events into display-ready objects with linked
 * meetings and live status. Meetings stored with their event match exactly;
 * others match by same title (case-insensitive) plus time overlap.
 */
export function resolveEvents(
  raw: readonly CalendarEvent[],
  nowMs: number,
  recording: Recording | null,
  meetings: readonly MeetingItem[],
  eventMeetings: Record<string, number>,
  eventNotes: Record<string, string> = {},
): ResolvedEvent[] {
  const byId = new Map(meetings.map((m) => [m.id, m]));
  return raw.map((ev) => {
    const isSelfRec = recording !== null && recording.calendarEventId === ev.id;
    let linked: MeetingItem | null = null;
    if (!isSelfRec) {
      const linkedId = eventMeetings[ev.id];
      if (linkedId !== undefined) {
        linked = byId.get(linkedId) ?? null;
      }
      if (!linked) {
        const needle = ev.title.trim().toLowerCase();
        let bestOverlap = 0;
        for (const m of meetings) {
          if (recording && m.id === recording.meeting) continue;
          if (m.title.trim().toLowerCase() !== needle) continue;
          const mEnd = m.length !== null ? m.startedAt + m.length : m.startedAt + 60_000;
          const ov = overlapMs(ev.startMs, ev.endMs, m.startedAt, mEnd);
          if (ov > bestOverlap) {
            bestOverlap = ov;
            linked = m;
          }
        }
      }
    }

    let status: EventStatus;
    if (isSelfRec) status = "recording";
    else if (linked) status = "recorded";
    else if (nowMs >= ev.startMs && nowMs < ev.endMs) status = "now";
    else if (nowMs >= ev.endMs) status = "ended";
    else status = "upcoming";

    return {
      ...ev,
      dateIso: toLocalIso(ev.startMs),
      startLabel: fmtClock(ev.startMs),
      endLabel: fmtClock(ev.endMs),
      durationLabel: fmtDurationHms(ev.endMs - ev.startMs),
      status,
      linkedMeeting: linked,
      notePath: eventNotes[ev.id] ?? null,
    };
  });
}

export function remainingToday(events: readonly ResolvedEvent[], todayIso: string): ResolvedEvent[] {
  return events.filter((ev) => (ev.status === "now" || ev.status === "upcoming") && eventOverlapsDay(ev, todayIso));
}

export function pickDefaultTodayEvent(events: readonly ResolvedEvent[], todayIso: string): ResolvedEvent | null {
  const todayEvents = events.filter((ev) => eventOverlapsDay(ev, todayIso));
  return todayEvents.find((ev) => ev.status === "recording" || ev.status === "now" || ev.status === "upcoming")
    ?? todayEvents[0]
    ?? null;
}
