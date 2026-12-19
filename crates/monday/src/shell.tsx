// The frame every mode shares: which layout fits the window, which area a
// narrow window shows, and the parts each mode repeats.
import { ChevronLeft, Moon, PanelLeft, Settings as SettingsIcon, Sun, X } from "lucide-react";
import appIcon from "../src-tauri/icons/icon.svg";
import { createContext, useContext, useEffect, useRef, useState, useSyncExternalStore, type ReactNode, type TouchEvent } from "react";
import type { SettingsTab } from "./SettingsDialog";

/**
 * `wide` shows the sidebars beside the main area, `compact` one area at a time,
 * and `phone` the main area with drawers over it and the modes along the bottom.
 */
export type Layout = "wide" | "compact" | "phone";

/** The four modes. Each has its own left sidebar. */
export type Mode = "meetings" | "dictation" | "people" | "calendar";

/** The panels that support a meeting's note. */
export type Panel = "transcript" | "speakers";

/** The area a compact or phone window shows. A wide window shows them together. */
export type Pane = "list" | "main" | Panel;

/** A sideways phone has no room for a panel below the note, and shows it beside the note. */
export type Frame = { layout: Layout; sideways: boolean };

function frame(): Frame {
  const { innerWidth: width, innerHeight: height } = window;
  // A big phone held sideways is wider than 950 px, but its touch screen is still small.
  const smallTouch = window.matchMedia("(pointer: coarse)").matches && Math.min(screen.width, screen.height) <= 500;
  if (width <= 660 || (height <= 500 && (width < 950 || smallTouch))) {
    return { layout: "phone", sideways: width >= 560 && height <= 500 };
  }
  return { layout: width < 950 ? "compact" : "wide", sideways: false };
}

function onResize(changed: () => void) {
  window.addEventListener("resize", changed);
  return () => window.removeEventListener("resize", changed);
}

export function useFrame(): Frame {
  const layout = useSyncExternalStore(onResize, () => frame().layout);
  const sideways = useSyncExternalStore(onResize, () => frame().sideways);
  return { layout, sideways };
}

export type Shell = Frame & {
  pane: Pane;
  setPane: (pane: Pane) => void;
  /** A drawer is over the main area of a phone, which then takes no input. */
  covered: boolean;
  openSettings: (tab?: SettingsTab | null) => void;
  dark: boolean;
  /** Changes between light and dark colour schemes. */
  switchTheme: () => void;
  /** Shows the one-time touch swipe hint inside a phone view. */
  swipeHint: boolean;
  hideSwipeHint: () => void;
};

export const ShellContext = createContext<Shell | null>(null);

export function useShell(): Shell {
  const shell = useContext(ShellContext);
  if (!shell) throw new Error("useShell needs the app's shell");
  return shell;
}

/** Quiet inline phone swipe hint, matching V13's `.swipes` row inside the page. */
export function SwipeHint({ text }: { text: string }) {
  const { layout, swipeHint, hideSwipeHint } = useShell();
  if (!swipeHint || layout !== "phone") return null;
  return (
    <div className="swipe-hint">
      <span>{text}</span>
      <button type="button" className="icon-btn" aria-label="Hide this hint" onClick={hideSwipeHint}>
        <X size={16} aria-hidden="true" />
      </button>
    </div>
  );
}

/** A left sidebar's heading. As a phone drawer it also closes the drawer and leads to Settings. */
export function SideHead({ title, children }: { title: string; children?: ReactNode }) {
  const { layout, setPane, openSettings } = useShell();
  const drawer = layout === "phone";
  return (
    <div className="side-head">
      {drawer && (
        <button type="button" className="icon-btn" data-drawer-focus="" aria-label={`Close ${title}`} onClick={() => setPane("main")}>
          <PanelLeft size={18} aria-hidden="true" />
        </button>
      )}
      <h2>{title}</h2>
      <span className="sp" />
      {children}
      {drawer && (
        <button type="button" className="icon-btn" aria-label="Settings" onClick={() => openSettings()}>
          <SettingsIcon size={18} aria-hidden="true" />
        </button>
      )}
    </div>
  );
}

export function ThemeButton() {
  const { dark, switchTheme } = useShell();
  const label = dark ? "Use light theme" : "Use dark theme";
  return (
    <button type="button" className="icon-btn" aria-label={label} title={label} onClick={switchTheme}>
      {dark ? <Sun size={18} aria-hidden="true" /> : <Moon size={18} aria-hidden="true" />}
    </button>
  );
}

/** The bottom of a phone's drawer: what a wider window keeps in its ribbon. */
export function DrawerFoot() {
  if (useShell().layout !== "phone") return null;
  return (
    <div className="drawer-foot">
      <img className="mark" src={appIcon} alt="" />
      <strong>Monday</strong>
      <span className="sp" />
      <ThemeButton />
    </div>
  );
}

/**
 * The bar above a mode's main area. On a phone it opens the sidebar, and in a
 * compact window it switches between the mode's areas.
 */
export function MainBar({ title, areas, back, children }: {
  title: string;
  /** The mode's areas, for a compact window. */
  areas: readonly { pane: Pane; label: string }[];
  /** The place a link was followed from, if one was. */
  back: { label: string; go: () => void } | undefined;
  children?: ReactNode;
}) {
  const { layout, pane, setPane, covered } = useShell();
  return (
    <header className="mainbar" inert={covered}>
      {layout === "phone" && (
        <button type="button" className="icon-btn" aria-label={`Show ${areas[0].label}`} aria-expanded={pane === "list"}
          onClick={() => setPane("list")}>
          <PanelLeft size={18} aria-hidden="true" />
        </button>
      )}
      {back && (
        <button type="button" className="btn ghost back-btn" onClick={back.go}>
          <ChevronLeft size={16} aria-hidden="true" /> {back.label}
        </button>
      )}
      {layout === "compact" ? (
        <div className="seg areas" role="group" aria-label="Areas">
          {areas.map((area) => (
            <button key={area.pane} type="button" aria-pressed={pane === area.pane} onClick={() => setPane(area.pane)}>
              {area.label}
            </button>
          ))}
        </div>
      ) : <span className="mainbar-title">{title}</span>}
      <span className="sp" />
      {children}
    </header>
  );
}

const typing = 'input, textarea, select, [contenteditable="true"]';

/**
 * Touch handlers that report a sideways swipe. Scrolling, pinching, selecting
 * text, typing and anything that starts on a slider or text box are left alone.
 */
export function useSwipe(enabled: boolean, swiped: (direction: "left" | "right") => void) {
  const start = useRef<{ x: number; y: number; at: number; sideways: boolean } | null>(null);
  if (!enabled) return {};
  const cancel = () => { start.current = null; };
  return {
    onTouchStart(event: TouchEvent<HTMLElement>) {
      const target = event.target as Element;
      // React also sends touches on a dialog or menu that is drawn elsewhere in the page.
      const ours = event.currentTarget.contains(target) && !target.closest(`${typing}, [data-no-swipe]`)
        && !document.activeElement?.matches(typing);
      const touch = event.touches[0];
      start.current = ours && event.touches.length === 1
        ? { x: touch.clientX, y: touch.clientY, at: event.timeStamp, sideways: false } : null;
    },
    onTouchMove(event: TouchEvent<HTMLElement>) {
      const from = start.current;
      if (!from) return;
      if (event.touches.length > 1) return cancel();
      if (from.sideways) return;
      const dx = Math.abs(event.touches[0].clientX - from.x);
      const dy = Math.abs(event.touches[0].clientY - from.y);
      if (Math.max(dx, dy) < 10) return;
      // The first 10 px tell a swipe from a scroll. A still finger is selecting text.
      if (dx < dy * 1.5 || event.timeStamp - from.at > 400) return cancel();
      from.sideways = true;
    },
    onTouchEnd(event: TouchEvent<HTMLElement>) {
      const from = start.current;
      cancel();
      const sel = document.getSelection();
      if (!from?.sideways || (sel && !sel.isCollapsed && sel.toString() !== "")) return;
      const dx = event.changedTouches[0].clientX - from.x;
      const dy = event.changedTouches[0].clientY - from.y;
      if (Math.abs(dx) >= 60 && Math.abs(dx) > Math.abs(dy) * 1.5) swiped(dx > 0 ? "right" : "left");
    },
    onTouchCancel: cancel,
  };
}

/**
 * Moves focus into a phone's drawer when it opens, and back to what opened it
 * when it closes. It goes to the close button, so the keyboard stays down.
 */
export function useDrawerFocus(layout: Layout, pane: Pane) {
  const opener = useRef<HTMLElement | null>(null);
  const last = useRef<Pane>("main");
  useEffect(() => {
    const before = last.current;
    last.current = layout === "phone" ? pane : "main";
    if (layout !== "phone" || before === pane) return;
    const focused = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (pane === "main") {
      if (!focused || focused === document.body || focused.closest("[inert]") || focused.offsetParent === null) {
        opener.current?.focus({ preventScroll: true });
      }
      opener.current = null;
      return;
    }
    if (before === "main") opener.current = focused;
    const closers = document.querySelectorAll<HTMLElement>("[data-drawer-focus]");
    const open = [...closers].find((button) => button.checkVisibility({ visibilityProperty: true }) && !button.closest("[inert]"));
    if (open && !open.closest("aside")?.contains(focused)) open.focus({ preventScroll: true });
  }, [layout, pane]);
}

const hintKey = "monday.swipe-hint";

/** Says once, on a touch screen, that a phone's sidebars open with a swipe. */
export function useSwipeHint() {
  const [shown, setShown] = useState(() => {
    try {
      return window.matchMedia("(pointer: coarse)").matches && localStorage.getItem(hintKey) === null;
    } catch {
      return false;
    }
  });
  return [shown, () => {
    setShown(false);
    try {
      localStorage.setItem(hintKey, "seen");
    } catch {
      // It would only show again.
    }
  }] as const;
}
