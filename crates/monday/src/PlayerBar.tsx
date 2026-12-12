import { Pause, Play, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, on } from "./api";
import type { Playhead } from "./bindings";
import { clock } from "./text";

/** In percent. */
const speeds = [75, 100, 125, 150, 175, 200];

/**
 * What `read` makes of where the player is, which moves many times a second.
 * Renders again only when that changes. `read` must be stable.
 */
export function usePlayhead<T>(playhead: Playhead | null, read: (at: number) => T): T | undefined {
  const given = () => (playhead ? read(playhead.at) : undefined);
  const [value, setValue] = useState(given);
  // Every overview brings a new one, even for a seek to the same place.
  useEffect(() => { setValue(given()); }, [playhead, read]);
  const listening = playhead?.playing ?? false;
  useEffect(() => {
    if (listening) return on("playhead", (moved) => setValue(read(moved))).stop;
  }, [listening, read]);
  return value;
}

const exactly = (at: number) => at;

/** Ledger meeting player: round 44px play button, h:mm:ss times, plain seek bar, speed. */
export function PlayerBar({ playhead, end, speed, seek, close, run }: {
  playhead: Playhead;
  /** Where the meeting ends, in ms. */
  end: number;
  speed: number;
  seek: (at: number, playing: boolean) => Promise<void>;
  close: () => void;
  run: (request: Promise<unknown>) => void;
}) {
  const at = usePlayhead(playhead, exactly) ?? playhead.at;
  /** Where the slider is while it is being moved. */
  const [moving, setMoving] = useState<number>();
  const example = playhead.example;
  // While an example clip plays, the meeting player stays paused at its saved position.
  const meetingPlaying = !example && playhead.playing;
  const safeEnd = Math.max(1, end);
  const meetingAt = example ? (example.returnTo ?? 0) : at;
  const shown = Math.min(Math.max(0, moving ?? meetingAt), safeEnd);
  const pct = (shown / safeEnd) * 100;

  // React's `onChange` is the DOM's `input`. This one waits for the release.
  const slider = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const element = slider.current;
    if (!element) return;
    const release = () => run(seek(element.valueAsNumber, meetingPlaying).finally(() => setMoving(undefined)));
    element.addEventListener("change", release);
    return () => element.removeEventListener("change", release);
  }, [seek, meetingPlaying, run]);

  function togglePlay() {
    if (example) {
      // Resuming the meeting returns from the example clip and plays from the saved position.
      run(seek(shown, true));
      return;
    }
    run(meetingPlaying ? api.pausePlayback() : api.resumePlayback());
  }

  return (
    <div className="player-shell">
      <div className="player-bar" role="group" aria-label="Meeting player">
        <button
          type="button"
          className="player-toggle"
          aria-label={meetingPlaying ? "Pause meeting" : "Play meeting"}
          onClick={togglePlay}
        >
          {meetingPlaying
            ? <Pause size={18} fill="currentColor" aria-hidden="true" />
            : <Play size={18} fill="currentColor" style={{ marginLeft: 2 }} aria-hidden="true" />}
        </button>

        <span className="player-time">
          {example ? `Paused at ${clock(shown)}` : clock(shown)}
        </span>

        <div className="scrub">
          <i className="pos" style={{ width: `${pct.toFixed(2)}%` }} aria-hidden="true" />
          <i className="knob" style={{ left: `${pct.toFixed(2)}%` }} aria-hidden="true" />
          <input
            ref={slider}
            type="range"
            aria-label="Position in meeting"
            aria-valuetext={clock(shown)}
            min={0}
            max={safeEnd}
            step={1000}
            value={shown}
            onChange={({ currentTarget }) => setMoving(currentTarget.valueAsNumber)}
          />
        </div>

        <span className="player-time player-end">{clock(safeEnd)}</span>

        <select
          className="player-speed"
          aria-label="Playback speed"
          title="Playback speed"
          value={speed}
          onChange={({ currentTarget }) => run(api.changeSetting({ kind: "playbackSpeed", percent: Number(currentTarget.value) }))}
        >
          {[...new Set([...speeds, speed])].sort((a, b) => a - b).map((p) => (
            <option key={p} value={p}>{p / 100}×</option>
          ))}
        </select>

        <button
          type="button"
          className="icon-btn"
          aria-label="Close player"
          title="Close player"
          onClick={example ? () => run(api.backToMeeting()) : close}
        >
          <X size={16} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
