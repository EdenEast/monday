import { Pause, Play, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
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
  useLayoutEffect(() => setValue(given), [playhead, read]);
  const listening = playhead?.playing ?? false;
  useEffect(() => {
    if (listening) return on("playhead", (moved) => setValue(read(moved))).stop;
  }, [listening, read]);
  return value;
}

const exactly = (at: number) => at;

/** Shown while a meeting is listened to, playing or paused. */
export function PlayerBar({ playhead, end, name, speed, seek, close, run }: {
  playhead: Playhead;
  /** Where the meeting ends. */
  end: number;
  /** Who is speaking. */
  name: string | undefined;
  speed: number;
  seek: (at: number, playing: boolean) => Promise<void>;
  close: () => void;
  run: (request: Promise<unknown>) => void;
}) {
  const at = usePlayhead(playhead, exactly) ?? playhead.at;
  /** Where the slider is while it is being moved. */
  const [moving, setMoving] = useState<number>();
  const { playing } = playhead;
  const shown = Math.min(moving ?? at, end);

  // React's `onChange` is the DOM's `input`. This one waits for the release.
  const slider = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const element = slider.current;
    if (!element) return;
    const release = () => run(seek(element.valueAsNumber, playing).finally(() => setMoving(undefined)));
    element.addEventListener("change", release);
    return () => element.removeEventListener("change", release);
  }, [seek, playing, run]);

  return <div className="player-bar" role="group" aria-label="Meeting player">
    <button className="player-close" aria-label="Close player" title="Close player" onClick={close}><X size={16} /></button>
    <button className="player-toggle" aria-label={playing ? "Pause meeting" : "Play meeting"}
      onClick={() => run(playing ? api.pausePlayback() : api.resumePlayback())}>
      {playing ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}
    </button>
    <span className="player-time">{clock(shown)}</span>
    <div className="player-position">
      <input ref={slider} type="range" aria-label="Position in meeting" aria-valuetext={clock(shown)} min={0} max={end} step={1000} value={shown}
        onChange={({ currentTarget }) => setMoving(currentTarget.valueAsNumber)} />
      <small>{playing ? "Playing" : "Paused"}{name !== undefined && ` · ${name}`}</small>
    </div>
    <span className="player-time player-end">{clock(end)}</span>
    <select className="player-speed" aria-label="Playback speed" title="Playback speed" value={speed}
      onChange={({ currentTarget }) => run(api.changeSetting({ kind: "playbackSpeed", percent: Number(currentTarget.value) }))}>
      {[...new Set([...speeds, speed])].sort((a, b) => a - b).map((percent) =>
        <option key={percent} value={percent}>{percent / 100}×</option>)}
    </select>
  </div>;
}
