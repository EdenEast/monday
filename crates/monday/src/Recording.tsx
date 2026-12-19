import { Bookmark, Megaphone, Mic, Monitor, Pause, Play, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { api } from "./api";
import type { Overview, Recording } from "./bindings";
import { canAutoWriteNotes } from "./notes";
import { clock } from "./text";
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

/** Mark moment, Pause or Resume, then Stop. Stop is outlined: filled red only means "recording now". */
function RecordingControls({ recording, run, iconSize }: { recording: Recording; run: Run; iconSize: number }) {
  const { paused } = recording;
  return (
    <>
      <button type="button" className="btn mark-btn" aria-label="Mark moment" title="Mark moment"
        onClick={() => run(api.markMoment())}>
        <Bookmark size={iconSize} aria-hidden="true" />
        <span className="mark-label">Mark<span className="more"> moment</span></span>
      </button>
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
 * The recording, on every screen until it stops, with Pause and Stop. This is
 * the only place that controls it. `open` shows the live meeting, and is left
 * out while that is already on screen.
 */
export function RecordingStrip({ overview, recording, run, open }: {
  overview: Overview;
  recording: Recording;
  run: Run;
  open?: () => void;
}) {
  const title = overview.meetings.find(({ id }) => id === recording.meeting)?.title ?? "Untitled meeting";
  return (
    <div className="recstrip" role="group" aria-label="Recording controls" data-paused={recording.paused || undefined}>
      <span className={recording.paused ? "status-badge paused" : "status-badge"}>
        {recording.paused ? <Pause size={12} strokeWidth={2.5} aria-hidden="true" /> : <span className="dot" aria-hidden="true" />}
        {recording.paused ? "Paused" : "Recording"} · <LiveTimer recording={recording} />
      </span>
      <span className="recstrip-title">{title}</span>
      <span className="sp" />
      {open && <button type="button" className="btn ghost" onClick={open}>Open<span className="more"> meeting</span></button>}
      <RecordingControls recording={recording} run={run} iconSize={13} />
    </div>
  );
}

/** The latest capture notice, such as a device switch. */
function CaptureNotice({ notice }: { notice: string | null }) {
  return notice === null ? null : <p className="capture-notice" role="status">{notice}</p>;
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

/** What is being recorded, whether dictation joins it, and what happens to the notes. Under a live meeting's own notes. */
export function RecordingDetails({ overview, recording, lines = [], run, openNotesSettings }: {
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
    <section className="livepanel" aria-label="Recording sources">
      <h2>{paused ? "Paused" : "Recording"}</h2>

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
        <CaptureNotice notice={overview.notice} />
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
    </section>
  );
}
