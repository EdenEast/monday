import { Mic, Play, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, on } from "./api";
import type { MicReading, Overview, SettingChange, ShortcutName, ShortcutSetting, ShortcutsMode } from "./bindings";
import { keyLabel } from "./text";

type Run = (request: Promise<unknown>) => void;

/** Numbers mic test starts across every view (Settings and Welcome setup), so the app
 * can refuse an old start that arrives after a newer one. */
let micTestStarts = 0;

type MicTestState =
  | { kind: "off" }
  | { kind: "opening" }
  | { kind: "on"; device: string; reading?: MicReading }
  | { kind: "failed"; problem: string };

/**
 * Opens the chosen microphone and shows what Monday receives from it. On
 * desktop it runs beside a recording, to check a mic before switching to it.
 * Android may silence one of two captures, so there it waits for the recording.
 */
export function MicTest({ mic, recording, mobile }: { mic: string | null; recording: boolean; mobile: boolean }) {
  const [test, setTest] = useState<MicTestState>({ kind: "off" });
  const [canPlay, setCanPlay] = useState(false);
  const live = test.kind === "on" || test.kind === "opening";
  // The start this window wants, if any. A start that answers after a
  // stop closes its own test, which the app ignores if a newer one (from
  // here or a reopened Settings) has replaced it.
  const wanted = useRef<number | undefined>(undefined);
  const release = () => {
    if (wanted.current !== undefined) void api.stopMicTest(wanted.current);
    wanted.current = undefined;
  };

  const start = () => {
    const id = ++micTestStarts;
    wanted.current = id;
    setCanPlay(false);
    setTest({ kind: "opening" });
    api.startMicTest(id).then(
      (device) => {
        if (wanted.current !== id) return void api.stopMicTest(id);
        setTest({ kind: "on", device });
      },
      (problem: unknown) => {
        if (wanted.current === id) setTest({ kind: "failed", problem: String(problem) });
      },
    );
  };
  const stop = () => { release(); setTest({ kind: "off" }); };
  const play = () => {
    const id = wanted.current;
    if (id === undefined) return;
    // The app stops the test itself before playing.
    wanted.current = undefined;
    setTest({ kind: "off" });
    // A test started meanwhile owns the display.
    api.playMicTest(id).then(
      () => { if (wanted.current === undefined) setCanPlay(false); },
      (problem: unknown) => {
        if (wanted.current === undefined) setTest({ kind: "failed", problem: String(problem) });
      },
    );
  };

  useEffect(() => {
    const listening = on("mic-test", (reading) => {
      if (reading.heard > 0) setCanPlay(true);
      setTest((test) => (test.kind === "on" ? { ...test, reading } : test));
    });
    return () => { release(); listening.stop(); };
  }, []);
  // Starting a recording ends the test (the app closes it); a new
  // microphone moves the test to it.
  useEffect(() => { if (live) stop(); }, [recording]);
  useEffect(() => { if (live) start(); }, [mic]);
  const blocked = recording && mobile;

  const reading = test.kind === "on" ? test.reading : undefined;
  return (
    <div className="field mic-test-field">
      <div>
        <strong>Test microphone</strong>
        <small>
          {test.kind === "on" ? <>Listening to <b>{test.device}</b>. Speak, then play it back.</>
            : test.kind === "opening" ? "Opening the microphone…"
            : blocked ? "Stop the recording to test the microphone."
            : "Check that Monday hears the right microphone."}
        </small>
        {live && (
          <div className="mic-meter" role="meter" aria-label="Microphone level"
            aria-valuemin={0} aria-valuemax={1} aria-valuenow={reading?.level ?? 0}>
            <div className="mic-meter-fill" data-clipped={reading?.clipped || undefined}
              style={{ width: `${Math.round((reading?.level ?? 0) * 100)}%` }} />
          </div>
        )}
        {reading?.sampleRateHz != null && (
          <small className="mic-test-format">
            {(reading.sampleRateHz / 1000).toLocaleString()} kHz · {reading.channels === 1 ? "mono" : `${reading.channels} channels`}
            {" · "}{Math.floor(reading.heard)} s received
            {reading.clipped && " · too loud, clipping"}
          </small>
        )}
        {test.kind === "on" && reading === undefined && <small className="mic-test-format">Waiting for audio…</small>}
        {reading?.problem && <p className="setting-problem">No audio: {reading.problem}</p>}
        {test.kind === "failed" && <p className="setting-problem">{test.problem}</p>}
      </div>
      <div className="field-ctl">
        {live ? (
          <>
            {/* Played back during a recording, the clip would be recorded as system audio. */}
            <button type="button" className="btn" onClick={play} disabled={!canPlay || recording}
              title={recording ? "Not while recording" : undefined}>
              <Play size={14} aria-hidden="true" /> Play back
            </button>
            <button type="button" className="btn" onClick={stop}>
              <Square size={14} aria-hidden="true" /> Stop
            </button>
          </>
        ) : (
          <button type="button" className="btn" onClick={start} disabled={blocked}>
            <Mic size={14} aria-hidden="true" /> Test
          </button>
        )}
      </div>
    </div>
  );
}

/** A chosen device that is unplugged stays chosen. */
export function DeviceSelect({ label, chosen, names, choose, disabled }: {
  label: string;
  chosen: string | null;
  names: readonly string[];
  choose: (device: string | null) => void;
  disabled?: boolean;
}) {
  return (
    <select aria-label={label} value={chosen ?? ""} disabled={disabled}
      onChange={({ currentTarget }) => choose(currentTarget.value || null)}>
      <option value="">System default</option>
      {names.map((name) => <option key={name} value={name}>{name}</option>)}
      {chosen !== null && !names.includes(chosen) && <option value={chosen}>{chosen} (not connected)</option>}
    </select>
  );
}

const modifierKeys = new Set(["Control", "Alt", "Shift", "Meta", "AltGraph"]);

/** True from the moment a user clicks "Change" until capture ends or is cancelled,
 * so leaving the step before the backend overview arrives still cancels capture. */
let capturePending = false;

/** Captures a shortcut key combination while `active` is true and the backend is in capture mode. */
export function useShortcutCapture(settings: Overview["settings"], run: Run, active = true) {
  const capturing: ShortcutName | null = settings.record.capturing ? "record"
    : settings.pause.capturing ? "pause"
    : settings.mark.capturing ? "mark"
    : settings.dictate.capturing ? "dictate"
    : settings.pasteLast.capturing ? "pasteLast"
    : settings.command.capturing ? "command"
    : settings.changeMode.capturing ? "changeMode"
    : null;
  const [problem, setProblem] = useState<string>();

  useEffect(() => {
    setProblem(undefined);
    if (!active || capturing === null) return;
    const which = capturing;
    const cancel = () => {
      capturePending = false;
      run(api.captureShortcut(null));
    };
    function press(event: KeyboardEvent) {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (event.key === "Escape") return cancel();
      if (modifierKeys.has(event.key)) return;
      const held = { control: event.ctrlKey, alt: event.altKey, shift: event.shiftKey, platform: event.metaKey };
      capturePending = false;
      api.recordShortcut(which, held, event.code).catch((error: unknown) => setProblem(String(error)));
    }
    window.addEventListener("keydown", press, true);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("keydown", press, true);
      window.removeEventListener("blur", cancel);
    };
  }, [active, capturing, run]);

  const wasActive = useRef(active);
  const capturingRef = useRef(capturing);
  capturingRef.current = capturing;
  useEffect(() => {
    if (wasActive.current && !active && (capturePending || capturingRef.current !== null)) {
      capturePending = false;
      run(api.captureShortcut(null));
    }
    wasActive.current = active;
  }, [active, run]);
  useEffect(() => () => {
    if (wasActive.current && (capturePending || capturingRef.current !== null)) {
      capturePending = false;
      run(api.captureShortcut(null));
    }
  }, [run]);

  return { capturing: active ? capturing : null, problem };
}

/** One shortcut: its keys, and a button that captures new ones while `useShortcutCapture` listens. */
export function ShortcutControl({ which, name, setting, mode, canConfigure, configure, portalId, command, problem, readOnly, run, change }: {
  which: ShortcutName;
  /** Names the shortcut in its buttons' labels. */
  name: string;
  setting: ShortcutSetting;
  mode: ShortcutsMode;
  canConfigure: boolean;
  configure: () => void;
  portalId: string;
  command: string;
  /** Why the keys pressed while capturing were refused. */
  problem: string | undefined;
  /** Shows the current shortcut without invoking capture or save commands (for preview mode). */
  readOnly?: boolean;
  run: Run;
  change: (change: SettingChange) => void;
}) {
  const { capturing } = setting;

  if (mode === "external") {
    return (
      <small style={{ maxWidth: 280 }}>
        Wayland gives shortcuts to your desktop. Bind a key there to <code>monday {command}</code>, such as {setting.defaultKeys}.
      </small>
    );
  }

  if (mode === "portal") {
    return <PortalShortcutControl name={name} setting={setting} portalId={portalId} canConfigure={canConfigure && !readOnly} configure={configure} />;
  }

  if (readOnly) {
    return (
      <div>
        <div className="field-ctl">
          <kbd>{keyLabel(setting.keys)}</kbd>
        </div>
        {setting.error && <p className="setting-problem">{setting.error}</p>}
      </div>
    );
  }

  return (
    <div>
      <div className="field-ctl">
        {capturing ? <span className="setting-value">Press new shortcut… (Esc to cancel)</span> : <kbd>{keyLabel(setting.keys)}</kbd>}
        <button type="button" className="btn" aria-label={`${capturing ? "Cancel" : "Change"} ${name} shortcut`}
          onClick={() => {
            capturePending = !capturing;
            run(api.captureShortcut(capturing ? null : which));
          }}>
          {capturing ? "Cancel" : "Change"}
        </button>
        {!capturing && setting.keys !== setting.defaultKeys && (
          <button type="button" className="btn ghost" onClick={() => change({ kind: "defaultShortcut", which })}>
            Use {keyLabel(setting.defaultKeys)}
          </button>
        )}
      </div>
      {(capturing ? problem : setting.error) && (
        <p className="setting-problem">{capturing ? problem : setting.error}</p>
      )}
    </div>
  );
}

/** One portal-managed shortcut: shows the desktop's active trigger and opens the desktop shortcut dialog. */
export function PortalShortcutControl({ name, setting, portalId, canConfigure, configure }: {
  name: string;
  setting: ShortcutSetting;
  portalId: string;
  canConfigure: boolean;
  configure: () => void;
}) {
  return (
    <div>
      <div className="field-ctl">
        {setting.keys !== ""
          ? <kbd>{keyLabel(setting.keys)}</kbd>
          : canConfigure
            ? <span className="setting-value">Not set</span>
            : <code>app.monday.Monday:{portalId}</code>}
        {canConfigure && (
          <button type="button" className="btn" aria-label={`Change ${name} shortcut`} onClick={configure}>
            Change
          </button>
        )}
      </div>
      {setting.error && <p className="setting-problem">{setting.error}</p>}
    </div>
  );
}
