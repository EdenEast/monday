import { Check, Copy, Lock, Mic, Settings as SettingsIcon, TriangleExclamationPoint, X } from "lucide-react";
import { useEffect, useRef, useState, type MouseEvent, type ReactNode, type RefObject } from "react";
import { api } from "./api";
import type { Dictated, LiveDictation, Overview, Pasted } from "./bindings";
import { DrawerFoot, SideHead, SwipeHint, useShell } from "./shell";
import { keyLabel } from "./text";

type Run = (request: Promise<unknown>) => void;

/** Keeps the cursor in the text box, where the dictated text will go. */
const keepFocus = (event: MouseEvent) => event.preventDefault();

const textBoxes = "textarea, input:not([type]), input[type=text], input[type=search]";

/** The text box used last, so finishing with the keyboard still puts the text in it. */
let lastBox: HTMLElement | null = null;
document.addEventListener("focusin", ({ target }) => {
  if (target instanceof HTMLElement && target.matches(textBoxes)) lastBox = target;
});
function returnToBox() {
  if (!document.activeElement?.matches(textBoxes) && lastBox?.checkVisibility() && !lastBox.closest("[inert]")) lastBox.focus();
}

/** Puts the cursor in `box` and starts listening, as the shortcut does hands-free. */
export function StartDictation({ overview, box, run, primary }: {
  overview: Overview;
  box: RefObject<HTMLTextAreaElement | null>;
  run: Run;
  primary?: boolean;
}) {
  function start() {
    const text = box.current;
    if (text && text !== document.activeElement) {
      text.focus();
      // A box nobody has used yet has its cursor before its text.
      if (text.selectionEnd === 0) text.setSelectionRange(text.value.length, text.value.length);
    }
    run(api.startDictation());
  }
  return (
    <button type="button" className={primary ? "btn primary" : "btn"} onMouseDown={keepFocus} onClick={start}
      disabled={!overview.models.ready || overview.starting || overview.dictating !== null}>
      <Mic size={15} aria-hidden="true" /> Start dictation
    </button>
  );
}

/** The dictation under way, on every screen, with Finish and Cancel. It sits beside the recording's own strip. */
export function DictationStrip({ live, run }: { live: LiveDictation; run: Run }) {
  const listening = live.phase === "listening";
  return (
    <div className="recstrip dictstrip" role="group" aria-label="Dictation controls" onMouseDown={keepFocus}>
      <span className="dictstrip-state" role="status">
        <Mic size={13} aria-hidden="true" />
        {listening ? (live.command ? "Listening for a command" : "Dictating") : "Writing your words…"}
      </span>
      {listening && (
        <span className="recstrip-title">
          {live.command ? "Say how to change the selected text." : "Your words go where the cursor is."}
        </span>
      )}
      <span className="sp" />
      {live.canCancel && (
        <button type="button" className="btn ghost" onClick={() => { returnToBox(); run(api.cancelDictation()); }}>
          <X size={13} aria-hidden="true" /> Cancel
        </button>
      )}
      {listening && (
        <button type="button" className="btn primary" onClick={() => { returnToBox(); run(api.finishDictation()); }}>
          <Check size={13} aria-hidden="true" /> Finish
        </button>
      )}
    </div>
  );
}

/**
 * Dictation: the recent ones in the sidebar, so one whose paste failed can
 * still be copied, and a box to practise in.
 */
export function DictationArea({ overview, run, bar }: {
  overview: Overview;
  run: Run;
  /** The bar above the main area. */
  bar: ReactNode;
}) {
  const { covered, openSettings } = useShell();
  const { settings, dictations } = overview;
  const hasKey = settings.shortcuts !== "external" && settings.dictate.keys !== "";
  const dictateKeys = keyLabel(settings.dictate.keys);
  const practice = useRef<HTMLTextAreaElement>(null);

  return (
    <>
      <aside className="library" aria-label="Recent dictations">
        <SideHead title="Recent dictations" />
        <div className="library-scroll">
          {settings.mobile ? (
            <p className="no-results">Dictating into other apps needs Monday on a computer.</p>
          ) : dictations.length === 0 ? (
            <p className="no-results">Nothing yet. Your last 10 dictations appear here, so you can copy one again.</p>
          ) : (
            <ul className="recent">
              {dictations.map((dictated) => <RecentDictation key={dictated.id} dictated={dictated} />)}
            </ul>
          )}
        </div>
        {!settings.mobile && (
          <div className="side-foot">
            <span>Text only. Cleared when Monday quits.</span>
            <button type="button" className="btn ghost" disabled={dictations.length === 0}
              onClick={() => run(api.clearDictations())}>
              Clear
            </button>
          </div>
        )}
        <DrawerFoot />
      </aside>
      {bar}
      <main className="main-col" inert={covered}>
        <div className="note-scroll">
        <SwipeHint text="Swipe right for recent dictations." />
        <div className="note-doc">
        <div className="doc-head">
          <h1>Dictation</h1>
          {!settings.mobile && (
            <button type="button" className="btn ghost" onClick={() => openSettings("dictation")}>
              <SettingsIcon size={15} aria-hidden="true" /> Dictation settings
            </button>
          )}
        </div>
        {settings.mobile ? (
          <p className="notes-empty">Dictating into other apps needs Monday on a computer. Here, you can record and review meetings.</p>
        ) : (
        <>
        <p className="lead">{hasKey
          ? <>Hold <kbd>{dictateKeys}</kbd> in any app and talk. Monday types what you say.</>
          : "Set a Dictate shortcut to talk instead of typing, in any app."}</p>

        <div className="try">
          <div className="try-head">
            <label htmlFor="dictation-try">Practise here</label>
            <StartDictation overview={overview} box={practice} run={run} primary />
          </div>
          <textarea id="dictation-try" ref={practice}
            placeholder={hasKey
              ? "Press Start dictation, or click here and use your shortcut. Your words will appear here."
              : settings.shortcuts === "portal"
                ? settings.canConfigureShortcuts
                  ? "Set a Dictate shortcut in Settings → Shortcuts, then hold it here and say something."
                  : "Bind app.monday.Monday:dictate in your compositor, then hold it here and say something."
                : "Click here, press your dictate key, say something, and press it again."} />
          <small>This box is not saved. What you dictate also appears in Recent dictations.</small>
        </div>

        <section className="policy">
          <h2>Dictating during a meeting</h2>
          <p role={overview.recording !== null && !overview.recording.paused ? "status" : undefined}>
            You can dictate while recording. {settings.dictation.recordInMeeting
              ? "Monday keeps dictated speech in its meeting mic track and labels it as dictation in the transcript."
              : "Monday leaves dictated speech out of its meeting mic track. Turn on “Record dictation in meetings” in Dictation settings to include it with a label in the transcript."}{" "}
            This does not mute you in your call app.
          </p>
        </section>
        <p className="privacy">
          <Lock size={13} aria-hidden="true" />
          <span>Monday turns your speech into text on this device.</span>
        </p>
        </>
        )}
        </div>
        </div>
      </main>
    </>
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
