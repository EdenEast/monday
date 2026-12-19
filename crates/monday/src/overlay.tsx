// The dictation overlay: one pill per state, in its own window that
// never takes focus. Rust shows and hides the window; this page only says
// what the latest `pill` event holds. ✕ stops and pastes nothing.
import "@fontsource-variable/inter";
import "./styles/overlay.css";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AudioLines, Bookmark, Check, Clipboard, Ear, Hourglass, MicOff, Sparkles, TriangleExclamationPoint, X } from "lucide-react";
import { StrictMode, useEffect, useRef, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import type { OverlayView, Pasted, Pill, Recipient } from "./bindings";
import { clock } from "./text";

const BARS = 7;
/** Each bar's share of the level, so they do not move as one. */
const SHAPE = [0.55, 0.8, 1, 0.9, 1, 0.75, 0.5];

function Overlay() {
  const [view, setView] = useState<OverlayView | null>(null);
  const [level, setLevel] = useState(0);
  const listeningSince = useListeningSince(view?.pill);

  useEffect(() => {
    let current = true;
    let receivedPill = false;
    const stopListeners: (() => void)[] = [];

    // Register listeners before reading the current pill so lazy first-use
    // mounts cannot miss a transition or overwrite a newer event with a stale
    // `invoke("overlay")` snapshot.
    void Promise.all([
      listen<OverlayView>("pill", ({ payload }) => {
        receivedPill = true;
        if (current) setView(payload);
      }),
      listen<number>("level", ({ payload }) => {
        if (current) setLevel(payload);
      }),
    ]).then(([stopPill, stopLevel]) => {
      if (!current) {
        stopPill();
        stopLevel();
        return;
      }
      stopListeners.push(stopPill, stopLevel);
      invoke<OverlayView | null>("overlay").then((shown) => {
        if (current && !receivedPill) setView(shown);
      }, () => {});
    });

    return () => {
      current = false;
      for (const stop of stopListeners) stop();
    };
  }, []);

  if (view === null) return null;
  return <PillView view={view} level={level} since={listeningSince} />;
}

/** When the current listening began, so the timer counts from there. */
function useListeningSince(pill: Pill | undefined) {
  const listening = pill?.kind === "listening";
  const since = useRef<number | null>(null);
  if (listening && since.current === null) since.current = Date.now();
  if (!listening) since.current = null;
  return since.current;
}

function PillView({ view, level, since }: { view: OverlayView; level: number; since: number | null }) {
  const { pill, escape, holdToTalk } = view;
  const stop = (
    <>
      {escape && <kbd aria-hidden="true">Esc</kbd>}
      <button type="button" className="x" aria-label="Stop and paste nothing" title="Stop and paste nothing"
        onClick={() => void invoke("cancel_dictation")}>
        <X size={15} aria-hidden="true" />
      </button>
    </>
  );
  switch (pill.kind) {
    case "listening": {
      const finish = !holdToTalk ? "Press again to finish" : pill.handsFree ? "Tap again to finish" : "Let go to paste";
      const label = pill.loading
        ? "Listening · loading the model"
        : pill.handsFree && holdToTalk ? "Listening · hands-free" : "Listening";
      return (
        <Shell icon={<span className="live-dot" />} label={label}
          hint={pill.loading ? `Keep talking. ${finish}.` : finish}
          end={<><Bars level={level} />{since !== null && <Timer since={since} />}{stop}</>} />
      );
    }
    case "transcribing":
      return <Shell icon={<><AudioLines size={16} aria-hidden="true" /><span className="busy" /></>} label="Writing it down…" end={stop} />;
    case "cleaning":
      return <Shell icon={<><Sparkles size={16} aria-hidden="true" /><span className="busy" /></>} label="Tidying up…" end={stop} />;
    case "rewriting":
      return <Shell icon={<><Sparkles size={16} aria-hidden="true" /><span className="busy" /></>} label="Rewriting…"
        hint={sentTo(pill.to)} end={stop} />;
    case "noSelection":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Select some text first"
        hint="Nothing was changed. Select text, then use the command key." />;
    case "selectionUnreadable":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Couldn’t read the selection"
        hint={unreadable(pill.why)} />;
    case "noCommandProvider":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Choose who rewrites first"
        hint="Settings → Dictation → Command mode" />;
    case "rewriteFailed":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Couldn’t rewrite that"
        hint="Your text was not changed. Try again." />;
    case "windowChanged":
      return <Shell tone="warn" icon={<Clipboard size={16} aria-hidden="true" />} label="Copied, not pasted"
        hint="Another window came in front. Paste it yourself, or use Paste last in the right window." />;
    case "unknownWindow":
      return <Shell tone="warn" icon={<Clipboard size={16} aria-hidden="true" />} label="Copied, not pasted"
        hint="Monday can’t tell which window has focus here. Paste it yourself, or use Paste last." />;

    case "pasted":
      return <Shell tone="ok" icon={<Check size={17} aria-hidden="true" />}
        label={`Paste sent · ${pill.words} ${pill.words === 1 ? "word" : "words"}`} />;
    case "marked":
      return <Shell tone="ok" icon={<Bookmark size={16} aria-hidden="true" />}
        label={`Marked · ${clock(pill.at)}`} />;
    case "copied":
      return <Shell tone="ok" icon={<Clipboard size={16} aria-hidden="true" />} label="Copied" hint="Paste it where you want it" />;
    case "blocked":
      return <Shell tone="warn" icon={<Clipboard size={16} aria-hidden="true" />} label="Copied, not pasted"
        hint="That app runs as administrator. Paste it yourself." />;
    case "notPasted":
      return <Shell tone="warn" icon={<Clipboard size={16} aria-hidden="true" />} label="Copied, not pasted"
        hint={escape ? "Windows refused the paste keys. Paste it yourself." : "Your desktop blocked the paste. Paste it yourself."} />;
    case "keysHeld":
      return <Shell tone="warn" icon={<Clipboard size={16} aria-hidden="true" />} label="Copied, not pasted"
        hint="Keys were still held down. Paste it yourself." />;
    case "noPasteTool":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Monday can’t paste here yet"
        hint="Install wtype or ydotool. The text is on the clipboard." />;
    case "noClipboard":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Couldn’t use the clipboard"
        hint="Nothing was pasted. Try again." />;
    case "silence":
      return <Shell tone="warn" icon={<Ear size={16} aria-hidden="true" />} label="Didn’t hear anything"
        hint="Check the microphone in Settings → Recording" />;
    case "noMic":
      return <Shell tone="warn" icon={<MicOff size={16} aria-hidden="true" />} label="No microphone"
        hint="Plug one in or allow access, then try again. Nothing was recorded." />;
    case "failed":
      return <Shell tone="warn" icon={<TriangleExclamationPoint size={16} aria-hidden="true" />} label="Couldn’t turn that into text"
        hint="Nothing was pasted or kept. Try again." />;
    case "cancelled":
      return <Shell icon={<X size={16} aria-hidden="true" />} label="Stopped · nothing pasted" />;
    case "modelsMissing":
      return <Shell tone="warn" icon={<Hourglass size={16} aria-hidden="true" />} label="Speech models are still downloading"
        hint="Dictation works when they finish" />;
    case "meetingRecording":
      return <Shell tone="warn" icon={<MicOff size={16} aria-hidden="true" />} label="Recording is starting"
        hint="Try dictating again once it starts" />;
  }
}

/** Where a rewrite's text goes, so a cloud provider is never a surprise. */
function sentTo(to: Recipient): string {
  switch (to) {
    case "thisDevice": return "On this device";
    case "anotherComputer": return "Sent to Ollama on another computer";
    case "anthropic": return "Sent to Anthropic";
    case "openAi": return "Sent to OpenAI";
  }
}

/** Why the copy keys could not be pressed. */
function unreadable(why: Pasted): string {
  switch (why) {
    case "blocked": return "That app runs as administrator. Nothing was changed.";
    case "noTool": return "Install wtype or ydotool. Nothing was changed.";
    case "keysHeld": return "Keys were still held down. Nothing was changed.";
    case "noClipboard": return "The clipboard couldn’t be used. Nothing was changed.";
    default: return "Your desktop blocked the copy keys. Nothing was changed.";
  }
}

function Shell({ icon, label, hint, end, tone }: {

  icon: ReactNode;
  label: string;
  hint?: string;
  end?: ReactNode;
  tone?: "ok" | "warn";
}) {
  return (
    <div className="pill" role="status" aria-live="polite">
      <span className={tone ? `ico ${tone}` : "ico"}>{icon}</span>
      <span className="lbl">{label}{hint && <small>{hint}</small>}</span>
      {end && <span className="end">{end}</span>}
    </div>
  );
}

function Bars({ level }: { level: number }) {
  return (
    <span className="bars" aria-hidden="true">
      {Array.from({ length: BARS }, (_, i) => (
        <i key={i} style={{ height: `${Math.round(3 + 15 * level * SHAPE[i]!)}px` }} />
      ))}
    </span>
  );
}

function Timer({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const tick = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(tick);
  }, []);
  const seconds = Math.max(0, Math.floor((now - since) / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  return (
    <span className="tm" aria-hidden="true">
      {Math.floor(seconds / 3600)}:{two(Math.floor(seconds / 60) % 60)}:{two(seconds % 60)}
    </span>
  );
}

const root = document.getElementById("root");
if (!root) throw new Error("Missing overlay root");
createRoot(root).render(<StrictMode><Overlay /></StrictMode>);
