import { Calendar as CalendarIcon, ChevronLeft, ChevronRight, RefreshCw, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import type { MeetingItem, Overview, Recording } from "./bindings";
import {
  addDays, addMonths, dateInVisibleRange, dowHeaders, fmtDayCompact, fmtDayFull, fmtDayLong,
  fmtDayShort, fmtDurationHms, fmtMonthHeading, fmtMonthShortDay, fmtRelativeUpdated, fmtWeekRange,
  isWeekendIso, monthGridBounds, parseIso, pickDefaultTodayEvent, remainingToday, startOfWeek,
  statusWord, toLocalIso,
  type CalendarViewMode, type EventStatus, type ResolvedEvent,
} from "./calendarModel";
import { LiveTimer } from "./Recording";
import { api } from "./api";
import { DrawerFoot, SideHead, useShell } from "./shell";
import { durationLabel, stateLabel, time } from "./text";
import type { CalendarController, SideMode } from "./useCalendar";

export type { SideMode };

function EventTag({ status, includeUpcoming = false }: { status: EventStatus; includeUpcoming?: boolean }) {
  if (status === "recording") {
    return <span className="cal-rec-pill"><span className="dot" aria-hidden="true" />Recording</span>;
  }
  if (status === "now") return <span className="cal-tag now">Now</span>;
  if (status === "recorded") return <span className="cal-tag ok">Recorded</span>;
  if (status === "ended") return <span className="cal-tag">Ended</span>;
  return includeUpcoming ? <span className="cal-tag">Upcoming</span> : null;
}

function useNarrowDesktop() {
  const [narrow, setNarrow] = useState(() => (typeof window !== "undefined" ? window.innerWidth <= 1040 : false));
  useEffect(() => {
    const mq = window.matchMedia("(max-width: 1040px)");
    const update = () => setNarrow(mq.matches);
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
  }, []);
  return narrow;
}

/** Recorded meetings by the local day they started, oldest first. */
function meetingsByDay(overview: Overview): Map<string, MeetingItem[]> {
  const days = new Map<string, MeetingItem[]>();
  for (const meeting of overview.meetings) {
    const iso = toLocalIso(meeting.startedAt);
    days.set(iso, [meeting, ...(days.get(iso) ?? [])]);
  }
  return days;
}

/**
 * The month to the left of the calendar. Choosing a day shows it. Days with
 * events have a dot, or days with meetings while no calendar is connected.
 */
export function CalendarSidebar({ overview, calendar, connect }: {
  overview: Overview;
  calendar: CalendarController;
  connect: () => void;
}) {
  const { setPane } = useShell();
  const { configured, todayIso, weekStart, focusDate, byDate, showDay } = calendar;
  const { start, weeks, month } = monthGridBounds(focusDate, weekStart);
  const source = overview.settings.calendar.sourceLabel ?? "Calendar";
  const recorded = useMemo(() => meetingsByDay(overview), [overview.meetings]);
  const days: ReadonlyMap<string, readonly unknown[]> = configured ? byDate : recorded;
  const what = configured ? "event" : "meeting";
  const go = (iso: string) => { showDay(iso); setPane("main"); };
  return (
    <aside className="library" aria-label="Month">
      <SideHead title="Calendar" />
      <div className="library-scroll">
        <div className="mini-month">
          <div className="mini-head">
            <strong aria-live="polite">{fmtMonthHeading(focusDate)}</strong>
            <button type="button" className="icon-btn" aria-label="Previous month" onClick={() => calendar.setFocusDate(addMonths(focusDate, -1))}>
              <ChevronLeft size={16} aria-hidden="true" />
            </button>
            <button type="button" className="icon-btn" aria-label="Next month" onClick={() => calendar.setFocusDate(addMonths(focusDate, 1))}>
              <ChevronRight size={16} aria-hidden="true" />
            </button>
          </div>
          <div className="mini-grid">
            {dowHeaders(weekStart).map((name) => <span key={name} aria-hidden="true">{name.slice(0, 1)}</span>)}
            {Array.from({ length: weeks * 7 }, (_, i) => {
              const iso = addDays(start, i);
              const date = parseIso(iso);
              const count = days.get(iso)?.length ?? 0;
              return (
                <button key={iso} type="button" className={date.getMonth() === month ? "mini-day" : "mini-day out"}
                  aria-label={`${fmtDayFull(iso)}${count > 0 ? `, ${count} ${count === 1 ? what : `${what}s`}` : ""}`}
                  aria-current={iso === todayIso ? "date" : undefined} aria-pressed={iso === focusDate}
                  onClick={() => go(iso)}>
                  {date.getDate()}
                  {count > 0 && <i aria-hidden="true" />}
                </button>
              );
            })}
          </div>
          <button type="button" className="btn" onClick={() => go(todayIso)}>Go to today</button>
        </div>
      </div>
      {!overview.settings.mobile && (
        <div className="side-foot">
          <span>{configured ? source : "Monday reads a calendar file on this device."}</span>
          <button type="button" className="btn ghost" onClick={connect}>{configured ? "Change" : "Connect"}</button>
        </div>
      )}
      <DrawerFoot />
    </aside>
  );
}

/** The main area while no calendar is connected: the meetings recorded on one day. */
export function RecordedDay({ overview, calendar, openMeeting, connect }: {
  overview: Overview;
  calendar: CalendarController;
  openMeeting: (meeting: number) => void;
  connect: () => void;
}) {
  const { covered } = useShell();
  const { focusDate, todayIso, showDay } = calendar;
  const meetings = useMemo(() => meetingsByDay(overview), [overview.meetings]).get(focusDate) ?? [];
  const { mobile } = overview.settings;
  return (
    <main className="main-col" inert={covered}>
      <div className="note-scroll">
        <div className="note-doc">
          <div className="doc-head">
            <h1>{focusDate === todayIso ? "Today" : fmtDayLong(focusDate)}</h1>
            <div className="day-step">
              <button type="button" className="icon-btn" aria-label="Previous day" onClick={() => showDay(addDays(focusDate, -1))}>
                <ChevronLeft size={18} aria-hidden="true" />
              </button>
              <button type="button" className="btn ghost" disabled={focusDate === todayIso} onClick={() => showDay(todayIso)}>Today</button>
              <button type="button" className="icon-btn" aria-label="Next day" onClick={() => showDay(addDays(focusDate, 1))}>
                <ChevronRight size={18} aria-hidden="true" />
              </button>
            </div>
          </div>
          {meetings.length === 0 ? <p className="notes-empty">No meetings were recorded on this day.</p> : (
            <ul className="day-meetings">
              {meetings.map((meeting) => (
                <li key={meeting.id}>
                  <button type="button" onClick={() => openMeeting(meeting.id)}>
                    <time dateTime={new Date(meeting.startedAt).toISOString()}>{time(meeting.startedAt)}</time>
                    <span>
                      <strong>{meeting.title}</strong>
                      <small>
                        {[meeting.length !== null && durationLabel(meeting.length), stateLabel(meeting, overview.processing, overview.redoing)]
                          .filter(Boolean).join(" · ")}
                      </small>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}
          {mobile ? (
            <p className="lead">These are the meetings you recorded. Upcoming events from a calendar need Monday on a computer.</p>
          ) : (
            <section className="policy">
              <h2>Upcoming meetings</h2>
              <p>Connect a calendar to see what is next, and to start a recording with its title filled in.</p>
              <div><button type="button" className="btn" onClick={connect}>Connect a calendar</button></div>
            </section>
          )}
        </div>
      </div>
    </main>
  );
}

/** The calendar's main area: Day, Week and Month, with the chosen event's details beside it. */
export function CalendarArea({
  overview, calendar, onOpenMeeting, onOpenLive, onOpenSettings,
}: {
  overview: Overview;
  calendar: CalendarController;
  onOpenMeeting: (meetingId: number) => void;
  onOpenLive: () => void;
  onOpenSettings: () => void;
}) {
  const isNarrow = useNarrowDesktop();
  const { covered } = useShell();
  const titleRef = useRef<HTMLHeadingElement>(null);
  const sideHeadingRef = useRef<HTMLHeadingElement>(null);
  const [liveMessage, setLiveMessage] = useState("");
  const { recording, starting, models, settings } = overview;
  const sourceLabel = settings.calendar.sourceLabel ?? "Calendar";
  const activeRecordingTitle = useMemo(() => {
    if (!recording) return "";
    return overview.meetings.find((m) => m.id === recording.meeting)?.title || "Active recording";
  }, [overview.meetings, recording]);

  const {
    nowMs, todayIso, weekStart, events, byDate, selectedEv, updatedAt, error, loading,
    view, setView, focusDate, setFocusDate, selectedDay, setSelectedDay,
    selectedEvId, setSelectedEvId, sideMode, setSideMode, sideOpen, setSideOpen,
  } = calendar;

  function announce(msg: string) {
    setLiveMessage("");
    requestAnimationFrame(() => setLiveMessage(msg));
  }

  function switchMode(next: CalendarViewMode) {
    if (next === view) return;
    if (sideMode === "day") {
      setFocusDate(selectedDay);
    } else if (selectedEv) {
      setFocusDate(selectedEv.dateIso);
      setSelectedDay(selectedEv.dateIso);
    }
    setView(next);
  }

  function step(dir: -1 | 1) {
    const next = view === "day" ? addDays(focusDate, dir)
      : view === "week" ? addDays(focusDate, dir * 7)
      : addMonths(focusDate, dir);
    setFocusDate(next);
    if (view === "day") setSelectedDay(next);
  }

  function goToday() {
    setFocusDate(todayIso);
    setSelectedDay(todayIso);
    const pick = pickDefaultTodayEvent(events, todayIso);
    setSelectedEvId(pick ? pick.id : null);
    setSideMode("event");
  }

  function pickEvent(ev: ResolvedEvent, fromSide = false) {
    const wasSelected = sideMode === "event" && selectedEvId === ev.id;
    setSelectedEvId(ev.id);
    setSelectedDay(ev.dateIso);
    if (view !== "month") setFocusDate(ev.dateIso);
    setSideMode("event");
    setSideOpen(true);
    announce(`Selected ${ev.title}`);
    if (fromSide || wasSelected) {
      requestAnimationFrame(() => sideHeadingRef.current?.focus());
    }
  }

  function pickDay(iso: string, focusSide = false) {
    const wasSelected = sideMode === "day" && selectedDay === iso;
    setSelectedDay(iso);
    if (view !== "month") setFocusDate(iso);
    setSideMode("day");
    setSideOpen(true);
    if (focusSide || wasSelected) {
      requestAnimationFrame(() => sideHeadingRef.current?.focus());
    }
  }

  function openDay(iso: string) {
    const keepEv = sideMode === "event" && selectedEv && selectedEv.dateIso === iso;
    setFocusDate(iso);
    setSelectedDay(iso);
    setView("day");
    if (!keepEv) {
      const first = (byDate.get(iso) ?? [])[0];
      setSelectedEvId(first ? first.id : null);
    }
    setSideMode("event");
    setSideOpen(true);
    requestAnimationFrame(() => titleRef.current?.focus());
  }

  function handleRefresh() {
    calendar.refresh();
    announce("Refreshing calendar");
  }

  const dayEvents = byDate.get(focusDate) ?? [];
  const heading = view === "day"
    ? `${focusDate === todayIso ? "Today · " : ""}${isNarrow ? fmtDayCompact(focusDate) : fmtDayFull(focusDate)}`
    : view === "week" ? fmtWeekRange(focusDate, weekStart)
    : fmtMonthHeading(focusDate);
  const countLabel = view === "day"
    ? `${dayEvents.length} ${dayEvents.length === 1 ? "timed event" : "timed events"}`
    : "";
  const freshness = error ? "Refresh failed" : loading && updatedAt === null ? "Loading…" : fmtRelativeUpdated(updatedAt, nowMs);
  const canStart = models.ready && !starting;

  return (
    <main className={sideOpen ? "main-col cal-body" : "main-col cal-body one"} inert={covered}>
      <div className="cal-pane">
        <div className="cal-hd">
          <div className="cal-hd-top">
            <div className="cal-nav-grp">
              <button type="button" className="btn cal-btn-sm" onClick={() => step(-1)}>
                <ChevronLeft size={15} aria-hidden="true" />Prev
              </button>
              <button type="button" className="btn cal-btn-sm" onClick={goToday}>Today</button>
              <button type="button" className="btn cal-btn-sm" onClick={() => step(1)}>
                Next<ChevronRight size={15} aria-hidden="true" />
              </button>
              <h1 className="cal-title" ref={titleRef} tabIndex={-1}>{heading}</h1>
            </div>
            <div className="cal-vseg" role="group" aria-label="Calendar view">
              {(["day", "week", "month"] as const).map((mode) => (
                <button
                  key={mode}
                  type="button"
                  aria-pressed={view === mode}
                  onClick={() => switchMode(mode)}
                >
                  {mode === "day" ? "Day" : mode === "week" ? "Week" : "Month"}
                </button>
              ))}
            </div>
          </div>
          <div className="cal-hd-meta">
            <span>{countLabel}</span>
            <div className="cal-hd-meta-r">
              <span>{sourceLabel} · {freshness}</span>
              <button type="button" className="btn cal-btn-xs" aria-expanded={sideOpen} aria-controls="calendar-side-panel"
                onClick={() => setSideOpen((open) => !open)}>
                {sideOpen ? "Hide details" : "Show details"}
              </button>
              {!error && (
                <button type="button" className="btn cal-btn-xs" disabled={loading} onClick={handleRefresh}>
                  <RefreshCw size={13} aria-hidden="true" />Refresh
                </button>
              )}
            </div>
          </div>
        </div>

        {error && (
          <div className="cal-err-banner" role="status">
            <span>
              <strong>Could not refresh {sourceLabel}.</strong> {error}
              {updatedAt !== null && ` Showing events from ${fmtRelativeUpdated(updatedAt, nowMs).replace(/^Updated /, "")}.`}
            </span>
            <div className="cal-err-acts">
              <button type="button" className="btn cal-btn-xs" disabled={loading} onClick={handleRefresh}>
                <RefreshCw size={13} aria-hidden="true" />Retry
              </button>
              <button type="button" className="link-btn" onClick={onOpenSettings}>Open calendar settings</button>
            </div>
          </div>
        )}

        {view === "day" && (
          <DayView
            focusDate={focusDate}
            todayIso={todayIso}
            dayEvents={dayEvents}
            sideMode={sideMode}
            selectedEvId={selectedEvId}
            onGoToday={goToday}
            onPickEvent={pickEvent}
            onOpenLive={onOpenLive}
            onOpenMeeting={onOpenMeeting}
          />
        )}

        {view === "week" && (
          <WeekView
            focusDate={focusDate}
            todayIso={todayIso}
            weekStart={weekStart}
            byDate={byDate}
            sideMode={sideMode}
            selectedDay={selectedDay}
            selectedEvId={selectedEvId}
            onGoToday={goToday}
            onPickDay={pickDay}
            onPickEvent={pickEvent}
          />
        )}

        {view === "month" && (
          <MonthView
            focusDate={focusDate}
            todayIso={todayIso}
            weekStart={weekStart}
            isNarrow={isNarrow}
            byDate={byDate}
            sideMode={sideMode}
            selectedDay={selectedDay}
            selectedEvId={selectedEvId}
            onPickDay={pickDay}
            onPickEvent={pickEvent}
          />
        )}

        <div className="sr-only" aria-live="polite" aria-atomic="true">{liveMessage}</div>
      </div>
      {sideOpen && (
        <CalendarSidePanel
          headingRef={sideHeadingRef}
          view={view}
          sideMode={sideMode}
          selectedDay={selectedDay}
          selectedEv={selectedEv}
          todayIso={todayIso}
          dayEventsCount={dayEvents.length}
          selectedDayEvents={byDate.get(selectedDay) ?? []}
          sourceLabel={sourceLabel}
          recording={recording}
          activeRecordingTitle={activeRecordingTitle}
          canStart={canStart}
          onOpenDay={openDay}
          onPickEvent={(ev) => pickEvent(ev, true)}
          onStartEvent={calendar.startRecordingForEvent}
          obsidian={settings.obsidian.on && !settings.mobile}
          onOpenMeeting={onOpenMeeting}
          onOpenLive={onOpenLive}
        />
      )}
    </main>
  );
}

function DayView({
  focusDate, todayIso, dayEvents, sideMode, selectedEvId,
  onGoToday, onPickEvent, onOpenLive, onOpenMeeting,
}: {
  focusDate: string;
  todayIso: string;
  dayEvents: readonly ResolvedEvent[];
  sideMode: SideMode;
  selectedEvId: string | null;
  onGoToday: () => void;
  onPickEvent: (ev: ResolvedEvent) => void;
  onOpenLive: () => void;
  onOpenMeeting: (meetingId: number) => void;
}) {
  if (dayEvents.length === 0) {
    return (
      <div className="cal-center">
        <div className="cal-center-box">
          <h2>No events in view</h2>
          <p>There are no timed events for {fmtDayLong(focusDate)}. All-day and cancelled events are skipped.</p>
          {focusDate !== todayIso && (
            <div><button type="button" className="btn cal-btn-sm" onClick={onGoToday}>Back to today</button></div>
          )}
        </div>
      </div>
    );
  }
  return (
    <div className="cal-agenda-scroll">
      <div className="cal-agenda-list">
        {dayEvents.map((ev) => {
          const sel = sideMode === "event" && selectedEvId === ev.id;
          const selfRec = ev.status === "recording";
          return (
            <div
              key={ev.id}
              className={`cal-ev-row${sel ? " sel" : ""}${selfRec ? " is-rec" : ""}${ev.status === "ended" ? " ended" : ""}`}
            >
              <button
                type="button"
                className="cal-ev-row-main"
                aria-pressed={sel}
                onClick={() => onPickEvent(ev)}
              >
                <span className="cal-ev-time">{ev.startLabel}–{ev.endLabel}</span>
                <span className="cal-ev-info">
                  <span className="cal-ev-title">{ev.title}</span>
                  <EventTag status={ev.status} />
                </span>
              </button>
              {selfRec && (
                <button type="button" className="btn cal-btn-sm" aria-label={`Open active recording ${ev.title}`} onClick={onOpenLive}>
                  Open active recording
                </button>
              )}
              {!selfRec && ev.linkedMeeting && (
                <button
                  type="button"
                  className="btn cal-btn-sm"
                  aria-label={`Open meeting ${ev.title}`}
                  onClick={() => onOpenMeeting(ev.linkedMeeting!.id)}
                >
                  Open meeting
                </button>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function WeekView({
  focusDate, todayIso, weekStart, byDate, sideMode, selectedDay, selectedEvId,
  onGoToday, onPickDay, onPickEvent,
}: {
  focusDate: string;
  todayIso: string;
  weekStart: 0 | 1;
  byDate: Map<string, ResolvedEvent[]>;
  sideMode: SideMode;
  selectedDay: string;
  selectedEvId: string | null;
  onGoToday: () => void;
  onPickDay: (iso: string) => void;
  onPickEvent: (ev: ResolvedEvent) => void;
}) {
  const start = startOfWeek(focusDate, weekStart);
  const days = Array.from({ length: 7 }, (_, i) => {
    const iso = addDays(start, i);
    return { iso, list: byDate.get(iso) ?? [] };
  });
  const headers = dowHeaders(weekStart);
  const total = days.reduce((sum, d) => sum + d.list.length, 0);
  if (total === 0) {
    return (
      <div className="cal-center">
        <div className="cal-center-box">
          <h2>No events in view</h2>
          <p>There are no timed events for {fmtWeekRange(focusDate, weekStart)}. All-day and cancelled events are skipped.</p>
          {!dateInVisibleRange(todayIso, "week", focusDate, weekStart) && (
            <div><button type="button" className="btn cal-btn-sm" onClick={onGoToday}>Back to today</button></div>
          )}
        </div>
      </div>
    );
  }
  const wkndHasEvents = days.some((d) => isWeekendIso(d.iso) && d.list.length > 0);
  const slimClass = !wkndHasEvents ? (weekStart === 0 ? " slim-wknd-sun" : " slim-wknd-mon") : "";
  return (
    <div className={`cal-week-grid${slimClass}`} data-no-swipe="">
      {days.map((day, idx) => {
        const isToday = day.iso === todayIso;
        const isWknd = isWeekendIso(day.iso);
        const isSelDay = sideMode === "day" && selectedDay === day.iso;
        const cnt = day.list.length;
        const lbl = `${isToday ? "Today, " : ""}${fmtDayFull(day.iso)}, ${cnt} ${cnt === 1 ? "event" : "events"}`;
        return (
          <div key={day.iso} className={`cal-wk-col${isWknd ? " wknd" : ""}${isToday ? " today-col" : ""}${isSelDay ? " sel-day" : ""}`}>
            <button
              type="button"
              className="cal-wk-hd"
              aria-label={lbl}
              aria-current={isToday ? "date" : undefined}
              aria-pressed={isSelDay}
              onClick={() => onPickDay(day.iso)}
            >
              <span className="cal-wk-dow">
                <span>{headers[idx]}</span>
                {isToday && <span className="cal-wk-today-lbl">Today</span>}
              </span>
              <span className="cal-wk-date">{parseIso(day.iso).getDate()}</span>
            </button>
            <div className="cal-wk-body">
              {day.list.map((ev) => {
                const sel = sideMode === "event" && selectedEvId === ev.id;
                const cls = (ev.status === "recording" ? "is-rec" : ev.status) + (sel ? " sel" : "");
                const aria = `${ev.startLabel} ${ev.title}, ${statusWord(ev.status)} (${ev.startLabel}–${ev.endLabel})`;
                return (
                  <button
                    key={ev.id}
                    type="button"
                    className={`cal-wk-ev ${cls}`}
                    title={`${ev.title} · ${ev.startLabel}–${ev.endLabel}`}
                    aria-label={aria}
                    aria-pressed={sel}
                    onClick={() => onPickEvent(ev)}
                  >
                    <span className="cal-wk-ev-t">{ev.startLabel}</span>
                    <span className="cal-wk-ev-n">{ev.title}</span>
                    {ev.status === "recording" && <span className="cal-wk-ev-s rec">Recording</span>}
                    {ev.status === "now" && <span className="cal-wk-ev-s now">Now</span>}
                    {ev.status === "recorded" && <span className="cal-wk-ev-s ok">Recorded</span>}
                    {ev.status === "ended" && <span className="cal-wk-ev-s ended">Ended</span>}
                  </button>
                );
              })}
            </div>
          </div>
        );
      })}
    </div>
  );
}

function MonthView({
  focusDate, todayIso, weekStart, isNarrow, byDate, sideMode, selectedDay, selectedEvId,
  onPickDay, onPickEvent,
}: {
  focusDate: string;
  todayIso: string;
  weekStart: 0 | 1;
  isNarrow: boolean;
  byDate: Map<string, ResolvedEvent[]>;
  sideMode: SideMode;
  selectedDay: string;
  selectedEvId: string | null;
  onPickDay: (iso: string, focusSide?: boolean) => void;
  onPickEvent: (ev: ResolvedEvent) => void;
}) {
  const { start, weeks, month } = monthGridBounds(focusDate, weekStart);
  const total = weeks * 7;
  const headers = dowHeaders(weekStart);
  return (
    <div className="cal-month-wrap">
      <div className="cal-mo-dows">
        {headers.map((h) => <span key={h}>{h}</span>)}
      </div>
      <div className="cal-mo-grid" style={{ gridTemplateRows: `repeat(${weeks}, minmax(0, 1fr))` }}>
        {Array.from({ length: total }, (_, i) => {
          const cIso = addDays(start, i);
          const cd = parseIso(cIso);
          const inMonth = cd.getMonth() === month;
          const isToday = cIso === todayIso;
          const isSelDay = sideMode === "day" && selectedDay === cIso;
          const list = byDate.get(cIso) ?? [];
          const rowSlots = weeks >= 6 ? 2 : 3;
          const maxVisible = list.length <= rowSlots ? rowSlots : rowSlots - 1;
          const shown = list.slice(0, maxVisible);
          const activeEv = list.find((e) => e.status === "recording") ?? list.find((e) => e.status === "now");
          const selEv = sideMode === "event" ? list.find((e) => e.id === selectedEvId) : undefined;
          if (activeEv && shown.length > 0 && !shown.some((e) => e.id === activeEv.id)) {
            shown[shown.length - 1] = activeEv;
          }
          if (selEv && shown.length > 0 && !shown.some((e) => e.id === selEv.id)) {
            const idx = activeEv && shown.length > 1 && shown[shown.length - 1].id === activeEv.id
              ? shown.length - 2
              : shown.length - 1;
            shown[idx] = selEv;
          }
          shown.sort((a, b) => list.indexOf(a) - list.indexOf(b));
          const extra = list.length - shown.length;
          const dayAria = `${isToday ? "Today, " : ""}${fmtDayFull(cIso)}, ${list.length} ${list.length === 1 ? "event" : "events"}`;
          const numLabel = (cd.getDate() === 1 || i === 0) && !inMonth ? fmtMonthShortDay(cIso) : String(cd.getDate());
          return (
            <div key={cIso} className={`cal-mo-cell${!inMonth ? " out" : ""}${isToday ? " today" : ""}${isSelDay ? " sel-day" : ""}`}>
              <button
                type="button"
                className="cal-mo-day-btn"
                aria-label={dayAria}
                aria-current={isToday ? "date" : undefined}
                aria-pressed={isSelDay}
                onClick={() => onPickDay(cIso)}
              >
                <span className="cal-mo-num">{numLabel}</span>
                {isToday && <span className="cal-mo-today-tag">Today</span>}
              </button>
              {shown.map((ev) => {
                const sel = sideMode === "event" && selectedEvId === ev.id;
                const stateCls = ev.status === "recording" ? "is-rec"
                  : ev.status === "now" ? "now"
                  : ev.status === "recorded" ? "recorded"
                  : ev.status === "ended" ? "ended" : "";
                const visLead = isNarrow ? ""
                  : ev.status === "recording" ? "Rec · "
                  : ev.status === "now" ? "Now · "
                  : ev.status === "recorded" ? "Recorded · "
                  : `${ev.startLabel} `;
                const aria = `${visLead}${ev.title}, ${ev.startLabel}–${ev.endLabel}, ${statusWord(ev.status)}`;
                return (
                  <button
                    key={ev.id}
                    type="button"
                    className={`cal-mo-ev ${stateCls}${sel ? " sel" : ""}`}
                    title={`${ev.title} · ${ev.startLabel}–${ev.endLabel} (${statusWord(ev.status)})`}
                    aria-label={aria}
                    aria-pressed={sel}
                    onClick={() => onPickEvent(ev)}
                  >
                    {(ev.status === "recording" || ev.status === "now") && <span className="mdot" aria-hidden="true" />}
                    {ev.status === "recorded" && (
                      <svg className="mchk" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                        <path d="M1.8 5.4L4.1 7.7L8.4 2.5" />
                      </svg>
                    )}
                    {ev.status === "recording" ? <span className="ms">Rec ·</span>
                      : ev.status === "now" ? <span className="ms">Now ·</span>
                      : ev.status === "recorded" ? <span className="ms ok">Recorded ·</span>
                      : <span className="mt">{ev.startLabel}</span>}
                    {ev.title}
                  </button>
                );
              })}
              {extra > 0 && (
                <button type="button" className="cal-mo-more" onClick={() => onPickDay(cIso, true)}>
                  {extra} {extra === 1 ? "more event" : "more events"}
                </button>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}

function CalendarSidePanel({
  headingRef, view, sideMode, selectedDay, selectedEv, todayIso,
  dayEventsCount, selectedDayEvents, sourceLabel, recording, activeRecordingTitle, canStart,
  onOpenDay, onPickEvent, onStartEvent, onOpenMeeting, onOpenLive, obsidian,
}: {
  headingRef: RefObject<HTMLHeadingElement | null>;
  view: CalendarViewMode;
  sideMode: SideMode;
  selectedDay: string;
  selectedEv: ResolvedEvent | null;
  todayIso: string;
  dayEventsCount: number;
  selectedDayEvents: readonly ResolvedEvent[];
  sourceLabel: string;
  recording: Recording | null;
  activeRecordingTitle: string;
  canStart: boolean;
  onOpenDay: (iso: string) => void;
  onPickEvent: (ev: ResolvedEvent) => void;
  onStartEvent: (ev: ResolvedEvent) => void;
  onOpenMeeting: (meetingId: number) => void;
  onOpenLive: () => void;
  /** Obsidian notes are on. */
  obsidian: boolean;
}) {
  const canRecordDay = selectedEv !== null && (selectedEv.dateIso === todayIso || selectedEv.status === "now");

  return (
    <aside className="cal-side" id="calendar-side-panel" aria-label={sideMode === "day" ? "Selected day" : "Event details"}>
      {sideMode === "day" ? (
        <>
          <div className="cal-side-hd">
            <h2 ref={headingRef} tabIndex={-1}>{selectedDay === todayIso ? "Today" : fmtDayLong(selectedDay)}</h2>
            {view !== "day" && (
              <button type="button" className="link-btn" onClick={() => onOpenDay(selectedDay)}>Open day</button>
            )}
          </div>
          {selectedDay === todayIso && (
            <p className="cal-muted" style={{ marginTop: -8 }}>{fmtDayLong(selectedDay)}</p>
          )}
          {selectedDayEvents.length === 0 ? (
            <p className="cal-muted">No timed events on this day.</p>
          ) : (
            <div className="cal-side-day-list">
              {selectedDayEvents.map((ev) => (
                <button
                  key={ev.id}
                  type="button"
                  className={`cal-side-ev-btn ${ev.status === "recording" ? "is-rec" : ev.status}`}
                  onClick={() => onPickEvent(ev)}
                >
                  <span className="cal-side-ev-top">
                    <strong>{ev.title}</strong>
                    <EventTag status={ev.status} />
                  </span>
                  <span className="cal-side-ev-meta">{ev.startLabel}–{ev.endLabel}</span>
                </button>
              ))}
            </div>
          )}
        </>
      ) : selectedEv ? (
        <>
          <div className="cal-side-hd">
            <h2 ref={headingRef} tabIndex={-1}>Event details</h2>
            {view !== "day" && (
              <button type="button" className="link-btn" onClick={() => onOpenDay(selectedEv.dateIso)}>Open day</button>
            )}
          </div>
          <div className="cal-ev-card">
            <div>
              {selectedEv.status === "recording" && recording ? (
                <span className="cal-rec-pill"><span className="dot" aria-hidden="true" />Recording · <LiveTimer recording={recording} /></span>
              ) : (
                <EventTag status={selectedEv.status} includeUpcoming />
              )}
            </div>
            <h3>{selectedEv.title}</h3>
            <div className="cal-kv">
              <div className="cal-kv-row">
                <span>Date</span>
                <span>{selectedEv.dateIso === todayIso ? `Today, ${fmtDayShort(selectedEv.dateIso)}` : fmtDayLong(selectedEv.dateIso)}</span>
              </div>
              <div className="cal-kv-row">
                <span>Time</span>
                <span>{selectedEv.startLabel}–{selectedEv.endLabel}</span>
              </div>
              <div className="cal-kv-row">
                <span>Duration</span>
                <span>{selectedEv.durationLabel}</span>
              </div>
              {selectedEv.linkedMeeting && selectedEv.linkedMeeting.length !== null && (
                <div className="cal-kv-row">
                  <span>Recording</span>
                  <span>{fmtDurationHms(selectedEv.linkedMeeting.length)}</span>
                </div>
              )}
              <div className="cal-kv-row">
                <span>Source</span>
                <span>{sourceLabel}</span>
              </div>
              {obsidian && selectedEv.notePath && (
                <div className="cal-kv-row">
                  <span>Note</span>
                  <span>{selectedEv.notePath}</span>
                </div>
              )}
            </div>
            {obsidian && (
              <div>
                <button type="button" className="btn cal-btn-sm" onClick={() => void api.prepObsidianNote(selectedEv.id)}>
                  {selectedEv.notePath ? "Open note in Obsidian" : "Prep note in Obsidian"}
                </button>
              </div>
            )}
            {selectedEv.status === "recording" ? (
              <div>
                <button type="button" className="btn primary" onClick={onOpenLive}>Open active recording</button>
              </div>
            ) : selectedEv.linkedMeeting ? (
              <div>
                <button type="button" className="btn primary" onClick={() => onOpenMeeting(selectedEv.linkedMeeting!.id)}>Open meeting</button>
              </div>
            ) : !canRecordDay ? (
              selectedEv.status !== "ended" && (
                <p className="cal-muted" style={{ fontSize: 12.5 }}>Start recording is available on the day of this event.</p>
              )
            ) : recording ? (
              <div className="cal-notice">
                <strong>Recording in progress</strong>
                <p>Stop &ldquo;{activeRecordingTitle}&rdquo; before starting a new recording for this event.</p>
                <div>
                  <button type="button" className="btn cal-btn-sm" onClick={onOpenLive}>Open active recording</button>
                </div>
              </div>
            ) : selectedEv.status === "ended" ? (
              <div>
                <button type="button" className="btn cal-btn-sm" disabled={!canStart} onClick={() => onStartEvent(selectedEv)}>
                  <span className="cal-rdot" aria-hidden="true" />Start recording
                </button>
              </div>
            ) : (
              <>
                <div>
                  <button type="button" className="btn primary" disabled={!canStart} onClick={() => onStartEvent(selectedEv)}>
                    <span className="cal-rdot" aria-hidden="true" />Start recording
                  </button>
                </div>
                <p className="cal-muted" style={{ fontSize: 12.5 }}>Pre-fills the meeting title.</p>
              </>
            )}
          </div>
        </>
      ) : (
        <>
          <h2 ref={headingRef} tabIndex={-1}>Event details</h2>
          <p className="cal-muted">
            {view === "day" && dayEventsCount === 0
              ? "No timed events on this day."
              : "Select an event to view its details."}
          </p>
        </>
      )}
    </aside>
  );
}

/** The "Up next" button above a mode's main area, and its popover. */
export function UpNextButton({
  events, todayIso, sourceLabel, isRecording, onLive, canStart,
  onStartEvent, onJumpEvent, onOpenCalendar, onOpenLive,
}: {
  events: readonly ResolvedEvent[];
  todayIso: string;
  sourceLabel: string;
  isRecording: boolean;
  onLive: boolean;
  canStart: boolean;
  onStartEvent: (ev: ResolvedEvent) => void;
  onJumpEvent: (ev: ResolvedEvent) => void;
  onOpenCalendar: () => void;
  onOpenLive: () => void;
}) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);

  const list = useMemo(() => remainingToday(events, todayIso), [events, todayIso]);
  const next = list[0];

  useEffect(() => {
    if (!next && open) setOpen(false);
  }, [next, open]);

  useEffect(() => {
    if (!open) return;
    requestAnimationFrame(() => {
      const firstBtn = listRef.current?.querySelector<HTMLButtonElement>("button");
      (firstBtn ?? closeRef.current)?.focus();
    });
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setOpen(false);
        requestAnimationFrame(() => triggerRef.current?.focus());
      }
    }
    function onPointerDown(e: MouseEvent) {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    }
    function onFocusIn(e: FocusEvent) {
      if (wrapRef.current && e.target instanceof Node && !wrapRef.current.contains(e.target)) {
        setOpen(false);
      }
    }
    document.addEventListener("keydown", onKey);
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("focusin", onFocusIn);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("focusin", onFocusIn);
    };
  }, [open]);

  if (!next) return null;

  return (
    <div className="upnext-wrap" ref={wrapRef}>
      <button
        ref={triggerRef}
        type="button"
        className={open ? "upnext-btn open" : "upnext-btn"}
        aria-haspopup="dialog"
        aria-controls="upnext-popover"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <CalendarIcon size={15} aria-hidden="true" />
        <span className="un-lbl">{next.status === "now" ? "Now:" : "Up next:"}</span>
        <span className="un-title">{next.title}</span>
        <span className="un-time">· {next.startLabel}</span>
      </button>
      {open && (
        <div className="upnext-pop" id="upnext-popover" role="dialog" aria-label="Today on calendar">
          <div className="upnext-pop-head">
            <strong>Today · {fmtDayShort(todayIso)}</strong>
            <button
              ref={closeRef}
              type="button"
              className="icon-btn"
              style={{ width: 28, height: 28 }}
              aria-label="Close"
              onClick={() => {
                setOpen(false);
                requestAnimationFrame(() => triggerRef.current?.focus());
              }}
            >
              <X size={15} aria-hidden="true" />
            </button>
          </div>
          {isRecording && (
            <div className="upnext-pop-banner">
              <span>Stop the active recording to start another.</span>
              {!onLive && (
                <button type="button" className="link-btn" onClick={() => { setOpen(false); onOpenLive(); }}>
                  Open active recording
                </button>
              )}
            </div>
          )}
          <div className="upnext-pop-list" ref={listRef}>
            {list.map((ev) => (
              <div key={ev.id} className="upnext-pop-row">
                <button
                  type="button"
                  className="upnext-pop-info"
                  onClick={() => { setOpen(false); onJumpEvent(ev); }}
                >
                  <span className="pr-title">{ev.title}</span>
                  <span className="pr-meta">
                    <span>{ev.startLabel}–{ev.endLabel}</span>
                    <EventTag status={ev.status} />
                  </span>
                </button>
                {!isRecording && (
                  <button
                    type="button"
                    className="btn cal-btn-xs"
                    disabled={!canStart}
                    aria-label={`Start recording ${ev.title}`}
                    onClick={() => { setOpen(false); onStartEvent(ev); }}
                  >
                    <span className="cal-rdot" aria-hidden="true" />Start recording
                  </button>
                )}
              </div>
            ))}
          </div>
          <div className="upnext-pop-foot">
            <span>{sourceLabel}</span>
            <button type="button" className="link-btn" onClick={() => { setOpen(false); onOpenCalendar(); }}>
              Open calendar
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

/** What is left of today, shown while preparing the next meeting. */
export function HomeCalendarSection({
  events, todayIso, canStart, onStartEvent, onJumpEvent, onOpenCalendar,
}: {
  events: readonly ResolvedEvent[];
  todayIso: string;
  canStart: boolean;
  onStartEvent: (ev: ResolvedEvent) => void;
  onJumpEvent: (ev: ResolvedEvent) => void;
  onOpenCalendar: () => void;
}) {
  const list = useMemo(() => remainingToday(events, todayIso), [events, todayIso]);
  return (
    <section className="home-cal-sec" aria-label="Today on your calendar">
      <div className="home-cal-hd">
        <h2>Today on your calendar</h2>
        <button type="button" className="link-btn" onClick={onOpenCalendar}>Open calendar</button>
      </div>
      {list.length === 0 ? (
        <div className="home-cal-empty">No more events today.</div>
      ) : (
        <div className="home-cal-list">
          {list.map((ev) => (
            <div key={ev.id} className="home-cal-row">
              <span className="cal-ev-time">{ev.startLabel}–{ev.endLabel}</span>
              <button type="button" className="home-cal-main" onClick={() => onJumpEvent(ev)}>
                <span className="home-cal-title">{ev.title}</span>
                <EventTag status={ev.status} />
              </button>
              <button
                type="button"
                className="btn cal-btn-sm"
                disabled={!canStart}
                aria-label={`Start recording ${ev.title}`}
                onClick={() => onStartEvent(ev)}
              >
                <span className="cal-rdot" aria-hidden="true" />Start recording
              </button>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
