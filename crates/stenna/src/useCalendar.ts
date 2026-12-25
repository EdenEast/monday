import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "./api";
import type { CalendarEvent, CalendarListing, Overview } from "./bindings";
import {
  dateInVisibleRange, dayEndMs, dayStartMs, detectWeekStart, eventInVisibleRange,
  groupEventsByDate, isoFromDate, parseIso, pickDefaultTodayEvent, resolveEvents,
  toLocalIso, visibleDateBounds,
  type CalendarViewMode, type ResolvedEvent,
} from "./calendarModel";

export type SideMode = "event" | "day";

export type CalendarController = {
  configured: boolean;
  nowMs: number;
  todayIso: string;
  weekStart: 0 | 1;
  todayEvents: ResolvedEvent[];
  events: ResolvedEvent[];
  byDate: Map<string, ResolvedEvent[]>;
  selectedEv: ResolvedEvent | null;
  updatedAt: number | null;
  error: string | null;
  loading: boolean;
  view: CalendarViewMode;
  setView: (mode: CalendarViewMode) => void;
  focusDate: string;
  setFocusDate: (iso: string) => void;
  selectedDay: string;
  setSelectedDay: (iso: string) => void;
  selectedEvId: string | null;
  setSelectedEvId: (id: string | null) => void;
  sideMode: SideMode;
  setSideMode: (mode: SideMode) => void;
  sideOpen: boolean;
  setSideOpen: (open: boolean | ((prev: boolean) => boolean)) => void;
  openToday: () => void;
  /** Shows one day in the calendar, from the sidebar's month. */
  showDay: (iso: string) => void;
  jumpToEvent: (ev: ResolvedEvent) => void;
  startRecordingForEvent: (ev: ResolvedEvent) => void;
  refresh: () => void;
};

/** Which recordings and Obsidian notes belong to the listed events. */
type Links = { meetings: Record<string, number>; notes: Record<string, string> };
const NO_LINKS: Links = { meetings: {}, notes: {} };
const linksOf = (listing: CalendarListing): Links => ({
  meetings: listing.eventMeetings,
  notes: listing.eventNotes,
});

/**
 * Owns all calendar tab state, split IPC queries (today vs. visible window),
 * single-owner selection reconciliation, and 5-minute/focus re-polling (#33).
 */
export function useCalendar({
  overview,
  desktop,
  active,
  onShowCalendar,
  onShowMeetings,
  onStartRecording,
}: {
  overview: Overview | null | undefined;
  desktop: boolean;
  active: boolean;
  onShowCalendar: () => void;
  onShowMeetings: () => void;
  onStartRecording: (title: string, eventId: string) => void;
}): CalendarController {
  const weekStart = useMemo(() => detectWeekStart(), []);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const todayIso = toLocalIso(nowMs);
  const ttlBucket = Math.floor(nowMs / 300_000);

  const [view, setView] = useState<CalendarViewMode>("day");
  const [focusDate, setFocusDate] = useState(todayIso);
  const [selectedDay, setSelectedDay] = useState(todayIso);
  const [selectedEvId, setSelectedEvId] = useState<string | null>(null);
  const [sideMode, setSideMode] = useState<SideMode>("event");
  const [sideOpen, setSideOpen] = useState(true);

  const [rawToday, setRawToday] = useState<CalendarEvent[]>([]);
  const [rawView, setRawView] = useState<CalendarEvent[]>([]);
  const [linksToday, setLinksToday] = useState<Links>(NO_LINKS);
  const [linksView, setLinksView] = useState<Links>(NO_LINKS);
  const [updatedAt, setUpdatedAt] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [refreshTick, setRefreshTick] = useState(0);
  const initializedRef = useRef(false);

  const calSettings = overview?.settings.calendar;
  const configured = desktop && calSettings?.configured === true;
  const sourceSeq = calSettings?.sourceSeq ?? 0;
  const settingsUpdatedAt = calSettings?.updatedAt ?? null;
  // Grows when a recording or note may have joined an event.
  const linksSeq = calSettings?.linksSeq ?? 0;

  useEffect(() => {
    const timer = setInterval(() => setNowMs(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);

  useEffect(() => {
    if (!configured) return;
    const onFocus = () => setRefreshTick((t) => t + 1);
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [configured]);

  // Reset cached events and initial selection whenever the source changes or turns off.
  useEffect(() => {
    setRawToday([]);
    setRawView([]);
    setLinksToday(NO_LINKS);
    setLinksView(NO_LINKS);
    setUpdatedAt(null);
    setError(null);
    setLoading(false);
    initializedRef.current = false;
  }, [configured, sourceSeq]);

  // Query 1: today only (for Home and Up next), independent of Calendar tab paging.
  useEffect(() => {
    if (!configured) return;
    let current = true;
    const startMs = dayStartMs(todayIso);
    const endMs = dayEndMs(todayIso);
    api.calendarEvents(startMs, endMs)
      .then((listing) => {
        if (!current) return;
        setRawToday(listing.events);
        setLinksToday(linksOf(listing));
        if (!active) {
          setUpdatedAt(listing.updatedAt ?? settingsUpdatedAt);
          setError(listing.error ?? null);
        }
      })
      .catch((err: unknown) => {
        if (!current) return;
        if (!active) setError(err instanceof Error ? err.message : String(err));
      });
    return () => { current = false; };
  }, [active, configured, linksSeq, refreshTick, settingsUpdatedAt, sourceSeq, todayIso, ttlBucket]);

  // Query 2: the whole month in view, which the sidebar always shows and which holds any day or week of it.
  const visBounds = useMemo(() => {
    const vis = visibleDateBounds("month", focusDate, weekStart);
    return { startMs: dayStartMs(vis.start), endMs: dayEndMs(vis.end) };
  }, [focusDate, weekStart]);

  useEffect(() => {
    if (!configured || !active) return;
    let current = true;
    setLoading(true);
    api.calendarEvents(visBounds.startMs, visBounds.endMs)
      .then((listing) => {
        if (!current) return;
        setRawView(listing.events);
        setLinksView(linksOf(listing));
        setUpdatedAt(listing.updatedAt ?? settingsUpdatedAt);
        setError(listing.error ?? null);
        setLoading(false);
      })
      .catch((err: unknown) => {
        if (!current) return;
        setError(err instanceof Error ? err.message : String(err));
        setLoading(false);
      });
    return () => { current = false; };
  }, [active, configured, linksSeq, refreshTick, settingsUpdatedAt, sourceSeq, ttlBucket, visBounds.endMs, visBounds.startMs]);

  const recording = overview?.recording ?? null;
  const meetings = overview?.meetings ?? [];

  const links = useMemo<Links>(
    () => ({
      meetings: { ...linksView.meetings, ...linksToday.meetings },
      notes: { ...linksView.notes, ...linksToday.notes },
    }),
    [linksToday, linksView],
  );
  const todayEvents = useMemo(
    () => resolveEvents(rawToday, nowMs, recording, meetings, links.meetings, links.notes),
    [links, meetings, nowMs, rawToday, recording],
  );
  const events = useMemo(
    () => resolveEvents(rawView, nowMs, recording, meetings, links.meetings, links.notes),
    [links, meetings, nowMs, rawView, recording],
  );
  const byDate = useMemo(() => groupEventsByDate(events), [events]);
  const selectedEv = useMemo(
    () => (selectedEvId ? events.find((e) => e.id === selectedEvId) ?? null : null),
    [events, selectedEvId],
  );

  // Single owner of selection reconciliation (prevents competing effects).
  useEffect(() => {
    if (!configured || !active) return;
    if (!initializedRef.current && events.length > 0 && dateInVisibleRange(todayIso, view, focusDate, weekStart)) {
      if (sideMode === "event" && selectedEvId === null) {
        const pick = pickDefaultTodayEvent(events, todayIso);
        if (pick) setSelectedEvId(pick.id);
      }
      initializedRef.current = true;
      return;
    }
    if (sideMode === "day") {
      if (view === "day") {
        if (selectedDay !== focusDate) setSelectedDay(focusDate);
      } else if (!dateInVisibleRange(selectedDay, view, focusDate, weekStart)) {
        if (view === "month") {
          const d = parseIso(focusDate);
          const td = parseIso(todayIso);
          setSelectedDay(
            d.getFullYear() === td.getFullYear() && d.getMonth() === td.getMonth()
              ? todayIso
              : isoFromDate(new Date(d.getFullYear(), d.getMonth(), 1)),
          );
        } else {
          setSelectedDay(focusDate);
        }
      }
      return;
    }
    if (selectedEv && !eventInVisibleRange(selectedEv, view, focusDate, weekStart)) {
      const first = (byDate.get(focusDate) ?? [])[0];
      setSelectedEvId(first ? first.id : null);
    }
  }, [active, byDate, configured, events, focusDate, selectedDay, selectedEv, selectedEvId, sideMode, todayIso, view, weekStart]);

  function openToday() {
    setFocusDate(todayIso);
    setSelectedDay(todayIso);
    const pick = pickDefaultTodayEvent(todayEvents.length > 0 ? todayEvents : events, todayIso);
    setSelectedEvId(pick ? pick.id : null);
    setSideMode("event");
    setView("day");
    initializedRef.current = true;
    onShowCalendar();
  }

  function showDay(iso: string) {
    setFocusDate(iso);
    setSelectedDay(iso);
    const first = iso === todayIso ? pickDefaultTodayEvent(events, iso) : (byDate.get(iso) ?? [])[0];
    setSelectedEvId(first ? first.id : null);
    setSideMode("event");
    setView("day");
    initializedRef.current = true;
  }

  function jumpToEvent(ev: ResolvedEvent) {
    setFocusDate(ev.dateIso);
    setSelectedDay(ev.dateIso);
    setSelectedEvId(ev.id);
    setSideMode("event");
    setSideOpen(true);
    setView("day");
    initializedRef.current = true;
    onShowCalendar();
  }

  function startRecordingForEvent(ev: ResolvedEvent) {
    onShowMeetings();
    onStartRecording(ev.title, ev.id);
  }

  function refresh() {
    setLoading(true);
    void api.refreshCalendar()
      .then(() => {
        setRefreshTick((t) => t + 1);
      })
      .catch((err: unknown) => {
        setError(err instanceof Error ? err.message : String(err));
        setLoading(false);
      });
  }

  return {
    configured,
    nowMs,
    todayIso,
    weekStart,
    todayEvents,
    events,
    byDate,
    selectedEv,
    updatedAt: updatedAt ?? settingsUpdatedAt,
    error,
    loading,
    view,
    setView,
    focusDate,
    setFocusDate,
    selectedDay,
    setSelectedDay,
    selectedEvId,
    setSelectedEvId,
    sideMode,
    setSideMode,
    sideOpen,
    setSideOpen,
    openToday,
    showDay,
    jumpToEvent,
    startRecordingForEvent,
    refresh,
  };
}
