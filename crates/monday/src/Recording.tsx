import { Megaphone, Mic, Monitor, Pause, Play, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Overview, Recording } from "./bindings";
import { canAutoWriteNotes } from "./notes";
import { clock, percent } from "./text";
import type { Line } from "./TranscriptLine";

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

/** Pause or Resume, then Stop. In Ledger, Stop is outlined (filled red is only for "recording now"). */
export function RecordingControls({ recording, run, iconSize }: { recording: Recording; run: Run; iconSize: number }) {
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
      <button type="button" className="btn" onClick={() => run(api.stopRecording())}>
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
      </button>
      {hintText !== null && (
        <div className="hint">
          <span>{hintText}</span>
        </div>
      )}
    </div>
  );
}

/** Formats how recently a source produced words, factually (no audio level meters). */
function sourceFreshness(paused: boolean, lastAtMs: number | undefined, recordedMs: number): { label: string; fresh: boolean } {
  if (paused) return { label: "Paused", fresh: false };
  if (lastAtMs === undefined) return { label: "Listening", fresh: false };
  const agoSec = Math.max(0, Math.round((recordedMs - lastAtMs) / 1000));
  if (agoSec <= 3) return { label: "words now", fresh: true };
  if (agoSec < 60) return { label: `words ${agoSec}s ago`, fresh: false };
  return { label: `words ${Math.round(agoSec / 60)}m ago`, fresh: false };
}

/** One source being recorded. It says what is captured and when words last arrived. */
function Source({ icon, name, device, status }: {
  icon: ReactNode; name: string; device: string; status: { label: string; fresh: boolean };
}) {
  return (
    <div className="srow">
      {icon}
      <strong>{name}</strong>
      <span className={status.fresh ? "heard fresh" : "heard"}>{status.label}</span>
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

/** Ledger right-hand panel shown while viewing a live or paused meeting (also Sources tab on phone). */
export function LivePanel({ overview, recording, lines = [], run, openNotesSettings }: {
  overview: Overview;
  recording: Recording;
  lines?: readonly Line[];
  run: Run;
  openNotesSettings: () => void;
}) {
  const { settings } = overview;
  const { notes } = settings;
  const paused = recording.paused;
  const lastMic = lines.findLast((l) => l.voice.kind === "me")?.at;
  const lastRemote = lines.findLast((l) => l.voice.kind === "remote")?.at;
  const micStatus = sourceFreshness(paused, lastMic, recording.recorded);
  const remoteStatus = sourceFreshness(paused, lastRemote, recording.recorded);

  return (
    <aside className="livepanel" aria-label="Recording sources">
      <div className="nh">
        <h2>{paused ? "Paused" : "Recording"}</h2>
      </div>

      {recording.remind && <ConsentReminder run={run} />}

      <div className="lp-sources">
        <Source
          icon={<Mic size={15} aria-hidden="true" />}
          name="Microphone"
          device={settings.mic ?? "Default microphone"}
          status={micStatus}
        />
        {!settings.mobile && (
          <Source
            icon={<Monitor size={15} aria-hidden="true" />}
            name="Computer audio"
            device={settings.output ?? "Default output"}
            status={remoteStatus}
          />
        )}
        <CaptureNotice notice={overview.notice} className="capture-notice" />
      </div>

      {!settings.mobile && (
        <div className="lp-dictation">
          <h3>Dictation</h3>
          <div className="row-check">
            <button
              type="button"
              className="toggle"
              role="switch"
              aria-checked={settings.dictation.recordInMeeting}
              aria-label="Record dictation in meeting"
              onClick={() => run(api.changeSetting({
                kind: "recordDictationInMeeting",
                on: !settings.dictation.recordInMeeting,
              }))}
            />
            <span>Record dictation in meeting</span>
          </div>
          <p className="lp-muted">
            {settings.dictation.recordInMeeting
              ? "Monday records dictated speech and labels it as dictation in the transcript. Notes and exports skip it."
              : "Monday leaves dictated speech out of its meeting mic track."}{" "}
            This does not mute you in your call app.
          </p>
        </div>
      )}

      <div className="lp-notes">
        <h3>Notes</h3>
        <p className="lp-muted">Notes are written after speakers are found.</p>
        {canAutoWriteNotes(notes) ? (
          <div className="row-check">
            <button type="button" className="toggle" role="switch" aria-checked={notes.autoNotes}
              aria-label="Write notes with Ollama automatically"
              onClick={() => run(api.changeSetting({ kind: "autoNotes", on: !notes.autoNotes }))} />
            <span>Write notes automatically with Ollama</span>
          </div>
        ) : notes.choice === "off" && (
          <p className="lp-muted">
            <button type="button" className="link-btn" onClick={openNotesSettings}>Set up notes</button>
          </p>
        )}
      </div>
    </aside>
  );
}
