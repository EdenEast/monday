import { Lock, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { CalendarChoice, Overview, SettingChange } from "./bindings";

type Run = (request: Promise<unknown>) => void;

export function CalendarPage({ settings, change, run }: {
  settings: Overview["settings"];
  change: (change: SettingChange) => void;
  run: Run;
}) {
  const { calendar } = settings;
  const [urlDraft, setUrlDraft] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const savedSeqRef = useRef(calendar.sourceSeq);

  // Clear the draft only after a new URL is accepted without a validation error.
  useEffect(() => {
    if (calendar.sourceSeq !== savedSeqRef.current) {
      savedSeqRef.current = calendar.sourceSeq;
      if (!calendar.urlError) setUrlDraft("");
    }
  }, [calendar.sourceSeq, calendar.urlError]);

  const canRefresh = (calendar.choice === "file" && calendar.file !== null)
    || (calendar.choice === "url" && calendar.hasUrl);

  function saveUrl() {
    const trimmed = urlDraft.trim();
    if (!trimmed) return;
    change({ kind: "calendarUrl", url: trimmed });
  }

  function clearUrl() {
    setUrlDraft("");
    change({ kind: "calendarUrl", url: "" });
  }

  async function refresh() {
    setRefreshing(true);
    try {
      await api.refreshCalendar();
    } catch {
      // Feed errors are surfaced through `calendar.error` in the overview update.
    } finally {
      setRefreshing(false);
    }
  }

  return (
    <>
      <div className="dbody-head">
        <div>
          <h3>Calendar</h3>
          <div className="sub">Name untitled meetings automatically when a recording finishes.</div>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Calendar source</strong>
          <small>
            Monday matches the event with the longest time overlap. Titles you type yourself are never replaced, and close ties stay untitled.
          </small>
        </div>
        <div className="field-ctl">
          <select
            aria-label="Calendar source"
            value={calendar.choice}
            onChange={({ currentTarget }) => change({ kind: "calendar", choice: currentTarget.value as CalendarChoice })}
          >
            <option value="off">Off</option>
            <option value="file">Local .ics file</option>
            <option value="url">Subscription link (.ics)</option>
          </select>
        </div>
      </div>

      {calendar.choice === "file" && (
        <div className="field">
          <div>
            <strong>Calendar file</strong>
            <small>Read directly from this device. Nothing is sent over the network.</small>
            <p className="setting-value" style={{ marginTop: 6 }}>{calendar.file ?? "No file chosen"}</p>
          </div>
          <div className="field-ctl">
            <button type="button" className="btn" onClick={() => run(api.chooseCalendarFile())}>Choose file…</button>
            {calendar.file !== null && (
              <button type="button" className="btn ghost" onClick={() => change({ kind: "calendarFileOff" })}>Clear</button>
            )}
          </div>
        </div>
      )}

      {calendar.choice === "url" && (
        <div className="field" style={{ alignItems: "flex-start" }}>
          <div style={{ flex: 1 }}>
            <strong>Subscription link</strong>
            <small>
              Must start with <code>https://</code>. Kept in a separate file (<code>calendar-links.json</code>), outside <code>settings.json</code>, and never written to logs.
            </small>
            {calendar.hasUrl && (
              <p className="setting-value" style={{ marginTop: 6 }}>
                Saved link{calendar.urlHost ? ` (${calendar.urlHost})` : ""}.
              </p>
            )}
            <div style={{ display: "flex", gap: 8, marginTop: 8, flexWrap: "wrap" }}>
              <input
                type="password"
                aria-label="Calendar subscription link"
                placeholder={calendar.hasUrl ? "Paste a new https:// link to replace it" : "https://…"}
                value={urlDraft}
                onChange={({ currentTarget }) => setUrlDraft(currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") saveUrl();
                }}
                style={{ flex: "1 1 240px", minWidth: 0 }}
              />
              <button type="button" className="btn" disabled={urlDraft.trim().length === 0} onClick={saveUrl}>
                Save link
              </button>
              {calendar.hasUrl && (
                <button type="button" className="btn ghost" onClick={clearUrl}>Clear</button>
              )}
            </div>
            {calendar.urlError && <p className="setting-problem" role="alert" style={{ marginTop: 6 }}>{calendar.urlError}</p>}
          </div>
        </div>
      )}

      {calendar.choice !== "off" && (
        <div className="field">
          <div>
            <strong>Test source</strong>
            <small>Checks that the calendar can be read and parsed now.</small>
            {calendar.status && <p className="setting-value" style={{ marginTop: 6 }}>{calendar.status}</p>}
            {calendar.error && <p className="setting-problem" role="alert">{calendar.error}</p>}
          </div>
          <div className="field-ctl">
            <button type="button" className="btn" disabled={!canRefresh || refreshing} onClick={() => void refresh()}>
              <RefreshCw size={14} aria-hidden="true" /> {refreshing ? "Checking…" : "Refresh"}
            </button>
          </div>
        </div>
      )}

      <div className="storage-note">
        <Lock size={16} aria-hidden="true" style={{ marginTop: 2 }} />
        <span>
          Events are parsed in memory only and are not saved to the database. All-day and cancelled events are skipped. Only a subscription link contacts the network, over HTTPS, when you refresh or when a recording finishes.
        </span>
      </div>
    </>
  );
}
