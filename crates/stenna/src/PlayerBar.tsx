import { Pause, Play, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { api, on } from "./api";
import type { Moment, Playhead } from "./bindings";
import { clock } from "./text";

/** In percent. */
const speeds = [75, 100, 125, 150, 175, 200];

/** Calm decorative bar waveform matching V13's `.wave` rhythm. */
const WAVE_BARS = Array.from(
  { length: 72 },
  (_, i) => Math.round(4 + 20 * Math.abs(Math.sin(i * 0.76) * Math.cos(i * 0.27))),
);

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

/** The meeting's player: V13 calm play button, tabular times, waveform seek track, and speed. */
export function PlayerBar({ playhead, idle, end, speed, moments = [], onSelectMoment, seek, close, run, children }: {
  playhead: Playhead;
  /** Nothing has been played yet, so playing starts it and there is nothing to close. */
  idle: boolean;
  /** Where the meeting ends, in ms. */
  end: number;
  speed: number;
  moments?: readonly Moment[];
  onSelectMoment?: (moment: Moment) => void;
  seek: (at: number, playing: boolean) => Promise<void>;
  close: () => void;
  run: (request: Promise<unknown>) => void;
  /** More for the bar, such as a phone's way to the transcript. */
  children?: ReactNode;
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
  const ratio = shown / safeEnd;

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
    if (idle) return run(seek(shown, true));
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
            ? <Pause size={18} strokeWidth={1.9} aria-hidden="true" />
            : <Play size={18} strokeWidth={1.9} aria-hidden="true" />}
        </button>

        <span className="player-time">
          {example ? `Paused at ${clock(shown)}` : clock(shown)}
        </span>

        <div className="scrub" data-no-swipe="">
          {WAVE_BARS.map((height, i) => (
            <i
              key={i}
              className={i < ratio * WAVE_BARS.length ? "past" : undefined}
              style={{ height }}
              aria-hidden="true"
            />
          ))}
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
          {moments.length > 0 && (
            <div className="scrub-ticks" aria-label="Marked moments on timeline">
              {moments.map((moment) => {
                const left = `${(Math.min(Math.max(0, moment.at), safeEnd) / safeEnd) * 100}%`;
                return (
                  <button
                    key={moment.id}
                    type="button"
                    className="scrub-tick"
                    style={{ left }}
                    aria-label={`Jump to marked moment at ${clock(moment.at)}`}
                    title={`Marked moment · ${clock(moment.at)}`}
                    onClick={() => onSelectMoment?.(moment)}
                  />
                );
              })}
            </div>
          )}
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

        {!idle && (
          <button
            type="button"
            className="icon-btn player-close"
            aria-label="Close player"
            title="Close player"
            onClick={example ? () => run(api.backToMeeting()) : close}
          >
            <X size={15} aria-hidden="true" />
          </button>
        )}
        {children}
      </div>
    </div>
  );
}
