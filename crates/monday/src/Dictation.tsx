import { Check, Copy, Lock, Settings as SettingsIcon, TriangleExclamationPoint } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";
import type { Dictated, Overview, Pasted } from "./bindings";
import { keyLabel } from "./text";

type Run = (request: Promise<unknown>) => void;

/**
 * The Dictation area: how to dictate, a box to practise in, and the recent
 * dictations, so one whose paste failed can still be copied.
 */
export function DictationArea({ overview, run, openSettings }: {
  overview: Overview;
  run: Run;
  openSettings: (tab: "dictation" | "shortcuts") => void;
}) {
  const { settings, dictations } = overview;
  const own = settings.ownShortcuts;
  const dictateKeys = keyLabel(settings.dictate.keys);

  return (
    <main className="dictation-area">
      <div className="dpane">
        <div className="dhead">
          <h2>Dictation</h2>
          <span className="ondevice"><Lock size={13} aria-hidden="true" /> Speech becomes text on this device</span>
          <span className="sp" />
          <button type="button" className="btn" onClick={() => openSettings("dictation")}>
            <SettingsIcon size={15} aria-hidden="true" /> Dictation settings
          </button>
        </div>
        <p className="dsub">
          {own
            ? <>Speak into any app. Hold the shortcut to talk and let go to paste. Or tap it to talk hands-free, and tap again to finish. <kbd>Esc</kbd> stops and pastes nothing.</>
            : <>Speak into any app. Press your dictate key to start and press it again to paste. Press your cancel key to stop without pasting. ✕ on the overlay does the same.</>}
        </p>

        {overview.recording !== null && (
          <p className="dwait" role="status">Dictation waits while a meeting records. Stop the recording to dictate.</p>
        )}

        <div className="howto">
          <Shortcut keys={own ? dictateKeys : null} command="dictate" title="Dictate"
            text="Turns your speech into text where you are typing." />
          <Shortcut keys={own ? keyLabel(settings.pasteLast.keys) : null} command="paste-last" title="Paste last"
            text="Pastes your last dictation again, where you are typing now." />
          {!own && (
            <Shortcut keys={null} command="cancel" title="Cancel"
              text="Stops and pastes nothing. Wayland keeps Esc from Monday, so give this its own key." />
          )}
        </div>
        <p className="cap">
          {own ? "" : "Bind these commands to keys in your desktop's keyboard settings. "}
          <button type="button" className="link-btn" onClick={() => openSettings("shortcuts")}>
            {own ? "Change keys in Settings → Shortcuts" : "See all commands"}
          </button>
        </p>

        <div className="try">
          <label htmlFor="dictation-try">Practise here</label>
          <textarea id="dictation-try"
            placeholder={own
              ? `Click here, hold ${dictateKeys} and say something. Let go to paste.`
              : "Click here, press your dictate key, say something, and press it again."} />
          <small>This box is not saved. What you dictate also appears in Recent dictations below.</small>
        </div>

        <div className="recent-head">
          <h3>Recent dictations</h3>
          <span className="sp" />
          <button type="button" className="btn ghost" disabled={dictations.length === 0}
            onClick={() => run(api.clearDictations())}>
            Clear
          </button>
        </div>
        {dictations.length === 0 ? (
          <p className="recent-empty">Nothing yet. Your last 10 dictations appear here, so you can copy one again.</p>
        ) : (
          <ul className="recent">
            {dictations.map((dictated) => <RecentDictation key={dictated.id} dictated={dictated} />)}
          </ul>
        )}
        <p className="privacy">
          <Lock size={13} aria-hidden="true" />
          <span>Monday keeps your last 10 dictations as text, in memory only. They are cleared when Monday quits. Audio is never kept.</span>
        </p>
      </div>
    </main>
  );
}

/** A card for one shortcut: its keys, or on Wayland the command to bind. */
function Shortcut({ keys, command, title, text }: { keys: string | null; command: string; title: string; text: string }) {
  return (
    <div className="how">
      <div className="k">{keys !== null ? <kbd>{keys}</kbd> : <code>monday {command}</code>}</div>
      <strong>{title}</strong>
      <small>{text}</small>
    </div>
  );
}

function RecentDictation({ dictated }: { dictated: Dictated }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const done = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(done);
  }, [copied]);
  const time = new Date(dictated.at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const why = notPasted(dictated.pasted);

  return (
    <li>
      <time dateTime={new Date(dictated.at).toISOString()}>{time}</time>
      <div>
        <p>{dictated.text}</p>
        {dictated.pasted === null && <div className="meta"><span>Pasting…</span></div>}
        {dictated.pasted === "copied" && (
          <div className="meta"><span className="badge">Copied</span><span>Left on the clipboard, as your settings ask.</span></div>
        )}
        {why !== null && (
          <div className="meta">
            <span className="badge fail"><TriangleExclamationPoint size={12} aria-hidden="true" /> Not pasted</span>
            <span>{why}</span>
          </div>
        )}
      </div>
      <div className="acts">
        <button type="button" className="btn" aria-label={`Copy dictation from ${time}`}
          onClick={() => void navigator.clipboard.writeText(dictated.text).then(() => setCopied(true))}>
          {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
    </li>
  );
}

/** Why a dictation was not pasted, or `null` if it was (or still may be). */
function notPasted(pasted: Pasted | null): string | null {
  switch (pasted) {
    case "blocked": return "That app runs as administrator, so Windows blocked the paste. The text was left on the clipboard.";
    case "noTool": return "Install wtype or ydotool to paste. The text was left on the clipboard.";
    case "refused": return "Your desktop blocked the paste, so the text was left on the clipboard.";
    case "keysHeld": return "Keys were still held down, so the text was left on the clipboard.";
    case "noClipboard": return "Monday couldn’t use the clipboard.";
    case "sent": case "copied": case null: return null;
  }
}
