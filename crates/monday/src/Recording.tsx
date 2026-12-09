import { Check, Lock, Megaphone, Mic, Pause, Play, Volume2, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Overview, Recording } from "./bindings";
import { canAutoWriteNotes, providerName } from "./notes";
import { clock, percent, shortKeys } from "./text";

type Run = (request: Promise<unknown>) => void;

/** Counts on from the time in the last overview. */
export function LiveTimer({ recording, className }: { recording: Recording; className?: string }) {
  // Time counted belongs to the overview it counts from, so a new one starts at 0 on its first render.
  const [tick, setTick] = useState({ recording, elapsed: 0 });
  const elapsed = tick.recording === recording ? tick.elapsed : 0;
  useEffect(() => {
    if (recording.paused) return;
    const since = performance.now();
    const timer = window.setInterval(() => setTick({ recording, elapsed: performance.now() - since }), 250);
    return () => window.clearInterval(timer);
  }, [recording]);
  return <span className={className} aria-label="Elapsed time">{clock(recording.recorded + elapsed)}</span>;
}

/** Pause or Resume, then Stop. */
function RecordingControls({ recording, run, iconSize }: { recording: Recording; run: Run; iconSize: number }) {
  const { paused } = recording;
  return (
    <>
      <button type="button" className={paused ? "btn primary" : "btn"}
        onClick={() => run(paused ? api.resumeRecording() : api.pauseRecording())}>
        {paused
          ? <Play size={iconSize} fill="currentColor" aria-hidden="true" />
          : <Pause size={iconSize} aria-hidden="true" />}
        {paused ? "Resume" : "Pause"}
      </button>
      <button type="button" className={paused ? "btn stop-outline" : "btn danger"} onClick={() => run(api.stopRecording())}>
        <span className="stop-sq" aria-hidden="true" /> Stop
      </button>
    </>
  );
}

/**
 * A recording kept in view outside the Meetings area, with Pause and Stop.
 * `open` shows the live meeting.
 */
export function RecordingStrip({ overview, recording, run, open }: {
  overview: Overview;
  recording: Recording;
  run: Run;
  open: () => void;
}) {
  const title = overview.meetings.find(({ id }) => id === recording.meeting)?.title ?? "Untitled meeting";
  return (
    <div className="recstrip" role="group" aria-label="Recording controls">
      {recording.paused ? <Pause size={14} aria-hidden="true" /> : <span className="dot" aria-hidden="true" />}
      <b>{recording.paused ? "Paused" : "Recording"} · <LiveTimer recording={recording} /></b>
      <span className="recstrip-title">{title}</span>
      <span className="sp" />
      <button type="button" className="btn ghost" onClick={open}>Open meeting</button>
      <RecordingControls recording={recording} run={run} iconSize={13} />
    </div>
  );
}

/** The latest capture notice, such as a device switch. */
function CaptureNotice({ notice, className }: { notice: string | null; className: string }) {
  return notice === null ? null : <p className={className} role="status">{notice}</p>;
}

/**
 * Compact dock at the bottom of the sidebar. `redundant` when the main column
 * shows the same controls; it is then hidden, except at phone width, where
 * the list and the main column take turns on screen.
 */
export function SidebarDock({ overview, run, started, redundant }: {
  overview: Overview;
  run: Run;
  started: () => void;
  redundant: boolean;
}) {
  const { recording, models, processing, settings } = overview;

  if (recording) {
    return (
      <div className="dock live" role="group" aria-label="Recording controls" data-redundant={redundant || undefined}>
        <div className="dock-live-top">
          {recording.paused ? <Pause size={14} aria-hidden="true" /> : <span className="dot" aria-hidden="true" />}
          <span className={recording.paused ? "lbl paused" : "lbl"}>
            {recording.paused ? "Paused" : "Recording"}
          </span>
          <LiveTimer recording={recording} className="tm" />
        </div>
        <CaptureNotice notice={overview.notice} className="dock-notice" />
        <div className="dock-live-acts">
          <RecordingControls recording={recording} run={run} iconSize={13} />
        </div>
      </div>
    );
  }

  const hintText = processing[0]
    ? `Processing · ${percent(processing[0].progress)}`
    : !models.ready
      ? "Waiting for the speech model"
      : null;

  return (
    <div className="dock" role="group" aria-label="Recording controls" data-redundant={redundant || undefined}>
      <button type="button" className="rec-btn" disabled={!models.ready || overview.starting}
        onClick={() => { started(); run(api.startRecording()); }}>
        <span className="r" aria-hidden="true" />
        Start recording
        {settings.shortcuts !== "external" && settings.record.keys !== "" && settings.record.error === null && (
          <span className="kbd">{shortKeys(settings.record.keys)}</span>
        )}
      </button>
      {hintText !== null && (
        <div className="hint">
          <Lock size={13} aria-hidden="true" />
          <span>{hintText}</span>
        </div>
      )}
    </div>
  );
}

/** One source being recorded. It says what is captured, not how loud it is: Monday has no live level to show. */
function Source({ icon, name, device, paused }: { icon: ReactNode; name: string; device: string; paused: boolean }) {
  return (
    <div className="track-row">
      <strong>{icon} {name}</strong>
      <span className={paused ? "capture paused" : "capture"}>{paused ? "Paused" : "On"}</span>
      <small title={device}>{device}</small>
    </div>
  );
}

/** "Let people know you're recording", until dismissed, while the setting is on (#18). */
function ConsentReminder({ run }: { run: Run }) {
  return (
    <div className="lp-card consent" role="note">
      <Megaphone size={16} aria-hidden="true" />
      <span>
        Let people know you’re recording
        <small>In some places the law requires everyone’s permission.</small>
      </span>
      <button type="button" className="icon-btn" aria-label="Dismiss reminder" onClick={() => run(api.dismissReminder())}>
        <X size={14} aria-hidden="true" />
      </button>
    </div>
  );
}

/** Right-hand control panel shown while viewing the live or paused meeting. */
export function LivePanel({ overview, recording, run, openNotesSettings }: {
  overview: Overview;
  recording: Recording;
  run: Run;
  openNotesSettings: () => void;
}) {
  const { settings } = overview;
  const { notes } = settings;
  const paused = recording.paused;
  const templateName = notes.templates.find((t) => t.id === notes.template)?.name ?? "General";

  return (
    <aside className="livepanel" aria-label="Recording controls">
      {recording.remind && <ConsentReminder run={run} />}
      <div className="lp-card">
        <div className={paused ? "lp-state paused" : "lp-state"} aria-live="polite">
          {paused ? <Pause size={15} aria-hidden="true" /> : <span className="dot" aria-hidden="true" />}
          <span>{paused ? "Paused · nothing is being recorded" : "Recording"}</span>
        </div>
        <div className="lp-time"><LiveTimer recording={recording} /></div>
        <div className="lp-actions">
          <RecordingControls recording={recording} run={run} iconSize={14} />
        </div>
      </div>

      <div className="lp-card">
        <div className="lp-label">{paused ? "Not recording while paused" : "Recording from"}</div>
        <Source icon={<Mic size={15} aria-hidden="true" />} name="Your microphone"
          device={settings.mic ?? "System default"} paused={paused} />
        {!settings.mobile && (
          <Source icon={<Volume2 size={15} aria-hidden="true" />} name="System audio"
            device={settings.output ?? "Calls, media, alerts"} paused={paused} />
        )}
        <CaptureNotice notice={overview.notice} className="capture-notice" />
      </div>

      <div className="lp-card">
        <div className="lp-label">When you stop</div>
        <div className="row-check">
          <span className="status-check" aria-hidden="true"><Check size={13} strokeWidth={2.6} /></span>
          <span>
            Speakers are separated
            <small>Always, on this device</small>
          </span>
        </div>
        <div className="row-check">
          {canAutoWriteNotes(notes) ? (
            <>
              <button type="button" className="toggle" role="switch" aria-checked={notes.autoNotes}
                aria-label="Write notes with Ollama automatically"
                onClick={() => run(api.changeSetting({ kind: "autoNotes", on: !notes.autoNotes }))} />
              <span>
                Write notes with Ollama
                <small>{templateName} template · stays on this device</small>
              </span>
            </>
          ) : (
            <span>
              {notes.choice === "claude" || notes.choice === "codex" ? `Notes with ${providerName(notes.choice)}` : "Meeting notes"}
              <small>
                {notes.recipient !== null ? (
                  `Asks before sending to ${notes.recipient}`
                ) : (
                  <>
                    Not set up yet ·{" "}
                    <button type="button" className="link-btn" onClick={openNotesSettings}>Configure</button>
                  </>
                )}
              </small>
            </span>
          )}
        </div>
      </div>
    </aside>
  );
}
