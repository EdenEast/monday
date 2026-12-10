import { Pause, Play, RotateCcw, RotateCw, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, on } from "./api";
import type { Playhead } from "./bindings";
import { clock } from "./text";

/** In percent. */
const speeds = [75, 100, 125, 150, 175, 200];
const BAR_COUNT = 96;
/** The waveform's height in its own units. Each bar is one unit wide, stretched to the track. */
const WAVE_HEIGHT = 22;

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

type TimelineActivity = { at: number; weight: number };

/** Builds a deterministic speech-activity waveform from transcript timings. */
function buildWaveform(activity: readonly TimelineActivity[], end: number): number[] {
  const safeEnd = Math.max(1, end);
  const buckets = new Array<number>(BAR_COUNT).fill(0);
  for (const item of activity) {
    const idx = Math.min(BAR_COUNT - 1, Math.max(0, Math.floor((item.at / safeEnd) * BAR_COUNT)));
    buckets[idx] += Math.max(1, item.weight);
  }
  const peak = Math.max(1, ...buckets);
  return buckets.map((val, i) => {
    const base = val > 0 ? 0.28 + 0.68 * (val / peak) : 0.14;
    const ripple = 0.08 * Math.abs(Math.sin(i * 0.71));
    return Math.round(Math.max(14, Math.min(100, (base + ripple) * 100)));
  });
}

type PinCluster = { start: number; end: number; mid: number; count: number };

/** Clusters timestamps that would otherwise overlap on the waveform. */
function clusterPins(times: readonly number[], end: number): PinCluster[] {
  if (!times.length || end <= 0) return [];
  const pcts = [...new Set(times)]
    .map((ms) => Math.max(0, Math.min(100, (ms / end) * 100)))
    .sort((a, b) => a - b);
  const groups: number[][] = [];
  for (const p of pcts) {
    const last = groups[groups.length - 1];
    if (last && p - last[last.length - 1] < 3.0) last.push(p);
    else groups.push([p]);
  }
  return groups.map((g) => ({
    start: g[0],
    end: g[g.length - 1],
    mid: (g[0] + g[g.length - 1]) / 2,
    count: g.length,
  }));
}

/** Shown while a meeting is listened to, playing or paused. */
export function PlayerBar({ playhead, exampleName, openSource, end, speed, activity, pinTimes, pinKind, seek, close, run }: {
  playhead: Playhead;
  exampleName: string | undefined;
  openSource: (segment: number) => void;
  /** Where the meeting ends, in ms. */
  end: number;
  speed: number;
  activity: readonly TimelineActivity[];
  pinTimes: readonly number[];
  pinKind: "citation" | "match";
  seek: (at: number, playing: boolean) => Promise<void>;
  close: () => void;
  run: (request: Promise<unknown>) => void;
}) {
  const at = usePlayhead(playhead, exactly) ?? playhead.at;
  /** Where the slider is while it is being moved. */
  const [moving, setMoving] = useState<number>();
  const { playing } = playhead;
  const example = playhead.example;
  const start = example?.clip.at ?? 0;
  const safeEnd = Math.max(start + 1, example?.clip.end ?? end);
  const duration = safeEnd - start;
  const shown = Math.min(Math.max(start, moving ?? at), safeEnd);
  const pct = ((shown - start) / duration) * 100;
  const playedBars = Math.round(((shown - start) / duration) * BAR_COUNT);

  const bars = useMemo(() => buildWaveform(example
    ? activity.filter(item => item.at >= start && item.at < safeEnd).map(item => ({ ...item, at: item.at - start }))
    : activity, duration), [activity, example, start, safeEnd, duration]);
  const clusters = useMemo(() => example ? [] : clusterPins(pinTimes, safeEnd), [example, pinTimes, safeEnd]);

  // React's `onChange` is the DOM's `input`. This one waits for the release.
  const slider = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const element = slider.current;
    if (!element) return;
    const release = () => run(seek(element.valueAsNumber, playing).finally(() => setMoving(undefined)));
    element.addEventListener("change", release);
    return () => element.removeEventListener("change", release);
  }, [seek, playing, run]);

  const jumpBy = (deltaMs: number) => {
    const target = Math.max(start, Math.min(safeEnd, shown + deltaMs));
    run(seek(target, playing));
  };

  const matchCls = pinKind === "match" ? " match" : "";

  return (
    <div className={example ? "player-shell example-player" : "player-shell"}>
      {example && <div className="example-player-heading">
        <strong>Speaker example · {exampleName ?? "Speaker"}</strong>
        <button type="button" className="btn" onClick={() => openSource(example.clip.segment)}>View in transcript</button>
        <button type="button" className="btn" onClick={() => run(api.backToMeeting())}>Back to meeting</button>
        {example.returnTo !== null && <small>Meeting saved at {clock(example.returnTo)}</small>}
      </div>}
      <div className="player-bar" role="group" aria-label={example ? "Speaker example player" : "Meeting player"}>
        {!example && <button type="button" className="player-skip" aria-label="Back 15 seconds" title="Back 15 seconds" onClick={() => jumpBy(-15_000)}>
          <RotateCcw size={15} aria-hidden="true" /> 15
        </button>}
        <button type="button" className="player-toggle" aria-label={example ? playing ? "Pause example" : "Resume example" : playing ? "Pause meeting" : "Play meeting"}
          onClick={() => run(playing ? api.pausePlayback() : api.resumePlayback())}>
          {playing ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" style={{ marginLeft: 2 }} />}
        </button>
        {!example && <button type="button" className="player-skip" aria-label="Forward 15 seconds" title="Forward 15 seconds" onClick={() => jumpBy(15_000)}>
          15 <RotateCw size={15} aria-hidden="true" />
        </button>}

        <span className="player-time">{clock(shown - start)}</span>

        <div className="track">
          <svg className="wave" viewBox={`0 0 ${BAR_COUNT} ${WAVE_HEIGHT}`} preserveAspectRatio="none" aria-hidden="true">
            {bars.map((h, i) => {
              const height = (h / 100) * WAVE_HEIGHT;
              return (
                <rect key={i} className={i < playedBars ? "p" : undefined}
                  x={i + 0.15} y={(WAVE_HEIGHT - height) / 2} width={0.7} height={height} />
              );
            })}
          </svg>
          <i className="playhead" style={{ left: `${pct.toFixed(2)}%` }} aria-hidden="true" />
          {clusters.map((cluster, idx) => cluster.count === 1 ? (
            <i key={idx} className={`pin${matchCls}`} style={{ left: `${cluster.mid.toFixed(2)}%` }} aria-hidden="true" />
          ) : (
            <span key={idx} aria-hidden="true">
              <i className={`pin-span${matchCls}`}
                style={{ left: `${cluster.start.toFixed(2)}%`, width: `${Math.max(1.4, cluster.end - cluster.start).toFixed(2)}%` }} />
              <i className={`pin cluster${matchCls}`} style={{ left: `${cluster.mid.toFixed(2)}%` }}>{cluster.count}</i>
            </span>
          ))}
          <input ref={slider} type="range" aria-label={example ? "Position in example" : "Position in meeting"} aria-valuetext={clock(shown - start)}
            min={start} max={safeEnd} step={example ? 100 : 1000} value={shown}
            onChange={({ currentTarget }) => setMoving(currentTarget.valueAsNumber)} />
        </div>

        <span className="player-time">{clock(duration)}</span>

        {example ? <span className="player-time">1×</span> : <select className="player-speed" aria-label="Playback speed" title="Playback speed" value={speed}
          onChange={({ currentTarget }) => run(api.changeSetting({ kind: "playbackSpeed", percent: Number(currentTarget.value) }))}>
          {[...new Set([...speeds, speed])].sort((a, b) => a - b).map((p) => (
            <option key={p} value={p}>{p / 100}×</option>
          ))}
        </select>}

        <button type="button" className="icon-btn" aria-label={example ? "Close example" : "Close player"} title={example ? "Close example" : "Close player"}
          onClick={example ? () => run(api.backToMeeting()) : close}>
          <X size={15} aria-hidden="true" />
        </button>
      </div>
    </div>
  );
}
