import { Check, Copy, Lock, Settings as SettingsIcon, TriangleExclamationPoint } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";
import type { Dictated, Overview, Pasted } from "./bindings";
import { keyLabel } from "./text";

type Run = (request: Promise<unknown>) => void;

/**
 * The Dictation area: a box to practise in, and the recent dictations so one
 * whose paste failed can still be copied.
 */
export function DictationArea({ overview, run, openSettings }: {
  overview: Overview;
  run: Run;
  openSettings: (tab: "dictation") => void;
}) {
  const { settings, dictations } = overview;
  const hasKey = settings.shortcuts !== "external" && settings.dictate.keys !== "";
  const dictateKeys = keyLabel(settings.dictate.keys);

  return (
    <main className="dictation-area">
      <div className="dpane">
        <div className="dhead">
          <h2>Dictation</h2>
          <span className="sp" />
          <button type="button" className="btn" onClick={() => openSettings("dictation")}>
            <SettingsIcon size={15} aria-hidden="true" /> Dictation settings
          </button>
        </div>
        {overview.recording !== null && !overview.recording.paused && (
          <p className="dictation-recording-note" role="status">
            You can dictate while recording. {settings.dictation.recordInMeeting
              ? "Monday keeps dictated speech in its meeting mic track and labels it as dictation in the transcript."
              : "By default, Monday leaves dictated speech out of its meeting mic track. Turn on “Record dictation in meetings” in Dictation settings to include it with a label in the transcript."}{" "}
            This does not mute you in your call app.
          </p>
        )}

        <div className="try">
          <label htmlFor="dictation-try">Practise here</label>
          <textarea id="dictation-try"
            placeholder={hasKey
              ? `Click here, hold ${dictateKeys} and say something. Let go to paste.`
              : settings.shortcuts === "portal"
                ? settings.canConfigureShortcuts
                  ? "Set a Dictate shortcut in Settings → Shortcuts, then hold it here and say something."
                  : "Bind app.monday.Monday:dictate in your compositor, then hold it here and say something."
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
          <span>The dictation history keeps your last 10 dictations as text only and clears when Monday quits.</span>
        </p>
      </div>
    </main>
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
    case "windowChanged": return "Another window came in front, so the text was left on the clipboard instead.";
    case "unknownWindow": return "Your desktop doesn’t say which window has focus, so the text was left on the clipboard instead.";

    case "sent": case "copied": case null: return null;
  }
}
