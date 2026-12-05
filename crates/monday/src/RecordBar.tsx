import { Circle, Mic, Pause, Play, Square } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";
import type { Overview, Recording } from "./bindings";
import { clock, percent } from "./text";

export function RecordBar({ overview, run, started }: {
  overview: Overview; run: (request: Promise<unknown>) => void; started: () => void;
}) {
  const { recording, models } = overview;
  return (
    <footer className="record-bar" aria-label="Recording controls">
      <span className="record-icon" data-recording={recording !== null && !recording.paused}><Mic size={19} /></span>
      <div className="record-state" aria-live="polite">
        <strong>{!recording ? "Ready to record" : recording.paused ? "Recording paused" : "Recording in progress"}</strong>
        <small>{hint(overview)}</small>
      </div>
      <div className="record-actions">
        {!recording
          ? <button className="primary" disabled={models.kind !== "ready"} onClick={() => { started(); run(api.startRecording()); }}>
              <Circle size={13} fill="currentColor" /> New recording
            </button>
          : <>
            <Timer recording={recording} />
            <button className="secondary" onClick={() => run(recording.paused ? api.resumeRecording() : api.pauseRecording())}>
              {recording.paused ? <Play size={15} /> : <Pause size={15} />}
              {recording.paused ? "Resume" : "Pause"}
            </button>
            <button className="primary stop" onClick={() => run(api.stopRecording())}><Square size={12} fill="currentColor" /> Stop</button>
          </>}
      </div>
    </footer>
  );
}

function hint({ recording, processing, models, notice, settings }: Overview) {
  if (recording) {
    if (recording.paused) return "Nothing is being recorded";
    return notice ?? (settings.mobile ? "The room, through this phone's microphone" : "Your microphone and computer audio, on this device");
  }
  if (processing[0]) return `Processing the last meeting · ${percent(processing[0].progress)}`;
  if (models.kind !== "ready") return "Waiting for the speech models";
  return settings.ownShortcuts && settings.record.error === null ? `Or press ${settings.record.keys} in any app` : "Audio stays on this device";
}

/** Counts on from the time in the last overview. */
function Timer({ recording }: { recording: Recording }) {
  const [elapsed, setElapsed] = useState(0);
  useEffect(() => {
    setElapsed(0);
    if (recording.paused) return;
    const since = performance.now();
    const tick = window.setInterval(() => setElapsed(performance.now() - since), 250);
    return () => window.clearInterval(tick);
  }, [recording]);
  return <span className="timer" aria-label="Elapsed time">{clock(recording.recorded + elapsed)}</span>;
}
