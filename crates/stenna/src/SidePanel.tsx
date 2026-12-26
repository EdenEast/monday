import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import { Ellipsis, PanelBottom, PanelRight, X } from "lucide-react";
import { useRef, useState, type PointerEvent, type ReactNode } from "react";
import type { PanelPrefs, PanelView, Side } from "./panels";
import { useShell, type Panel } from "./shell";

/** What a meeting's panels can do, owned by the app so they keep their place between meetings. */
export type Panels = {
  view: PanelView;
  prefs: PanelPrefs;
  /** On a phone, the panel sits below the note instead of over it. */
  below: boolean;
  setBelow: (below: boolean) => void;
  show: (panel: Panel) => void;
  hide: (panel: Panel) => void;
  move: (panel: Panel, side: Side) => void;
  reset: () => void;
  width: { now: number; min: number; max: number; set: (width: number) => void };
};

export const panelNames: Record<Panel, string> = { transcript: "Transcript", speakers: "Speakers" };

const other = (side: Side): Side => (side === "left" ? "right" : "left");

/**
 * One supporting panel beside the note. It stays on the page while hidden, so
 * moving or closing it keeps its place and anything half typed in it.
 */
export function SidePanel({ id, panels, count, about, footer, children }: {
  id: Panel;
  panels: Panels;
  /** Shown beside a panel's name, such as how many speakers there are. */
  count?: Partial<Record<Panel, number>>;
  /** Quiet meeting title shown below the panel tabs on desktop. */
  about?: string;
  /** Quiet footer hint aligned with the bottom player bar on desktop. */
  footer?: string;
  children: ReactNode;
}) {
  const { layout, sideways } = useShell();
  const { view, prefs } = panels;
  const wide = layout === "wide";
  const phone = layout === "phone";
  const side = prefs.side[id];
  const below = phone && panels.below && !sideways;
  const [over, setOver] = useState<Side>();

  const drag = useHeadDrag(wide || below, (x) => { if (wide) setOver(x < window.innerWidth / 2 ? "left" : "right"); }, (x, y) => {
    setOver(undefined);
    if (wide) {
      const to: Side = x < window.innerWidth / 2 ? "left" : "right";
      if (to !== side) panels.move(id, to);
    } else if (y < window.innerHeight * 0.25) panels.setBelow(false);
    else if (y > window.innerHeight * 0.8) panels.hide(id);
  }, () => setOver(undefined));

  return (
    <aside id={`panel-${id}`} className="panel" aria-label={panelNames[id]} hidden={!view.shown.includes(id)}
      data-side={wide ? side : undefined} data-below={below || undefined}>
      {wide && side === "right" && <PanelResizer {...panels.width} />}
      <div className="panel-head" {...drag} data-drag={wide || below || undefined} data-no-swipe={below || undefined}>
        {view.tabs(id).map((panel) => (
          <button key={panel} type="button" className="panel-tab" aria-pressed={panel === id}
            onClick={() => {
              if (panel === id) return;
              panels.show(panel);
              // This button is about to be hidden with its panel.
              requestAnimationFrame(() => document.querySelector<HTMLElement>(`#panel-${panel} .panel-tab[aria-pressed="true"]`)?.focus());
            }}>
            {panelNames[panel]}
            {count?.[panel] !== undefined && <span className="n">{count[panel]}</span>}
          </button>
        ))}
        <span className="sp" />
        {wide && (
          <Menu onAction={(value) => {
            if (value === "move") panels.move(id, other(side));
            if (value === "reset") panels.reset();
          }}>
            <MenuTrigger className="icon-btn" aria-label={`Move ${panelNames[id]}`} title="Move this panel">
              <Ellipsis size={16} aria-hidden="true" />
            </MenuTrigger>
            <MenuContent className="menu">
              <MenuItem value="move">Move to the {other(side)} sidebar</MenuItem>
              <MenuItem value="reset">Reset panels</MenuItem>
            </MenuContent>
          </Menu>
        )}
        {phone && !sideways && (
          <button type="button" className="icon-btn" onClick={() => panels.setBelow(!below)}
            aria-label={below ? "Show beside the note" : "Show below the note"}>
            {below ? <PanelRight size={18} aria-hidden="true" /> : <PanelBottom size={18} aria-hidden="true" />}
          </button>
        )}
        {layout !== "compact" && (
          <button type="button" className="icon-btn" data-drawer-focus="" aria-label={`Close ${panelNames[id]}`}
            title={`Close ${panelNames[id]}`} onClick={() => panels.hide(id)}>
            <X size={16} aria-hidden="true" />
          </button>
        )}
      </div>
      {over && <div className="drop-side" data-side={over} aria-hidden="true" />}
      {about && <div className="panel-about">{about}</div>}
      {children}
      {footer && <div className="panel-foot">{footer}</div>}
    </aside>
  );
}

/** Drags from a panel's header. Under 8 px it is still a click on a tab. */
function useHeadDrag(enabled: boolean, moved: (x: number) => void, dropped: (x: number, y: number) => void, ended: () => void) {
  const from = useRef<{ x: number; y: number; dragging: boolean } | null>(null);
  if (!enabled) return {};
  return {
    onPointerDown(event: PointerEvent<HTMLElement>) {
      if (event.isPrimary && event.button === 0) from.current = { x: event.clientX, y: event.clientY, dragging: false };
    },
    onPointerMove(event: PointerEvent<HTMLElement>) {
      const start = from.current;
      if (!start) return;
      if (!start.dragging) {
        if (Math.hypot(event.clientX - start.x, event.clientY - start.y) < 8) return;
        start.dragging = true;
        event.currentTarget.setPointerCapture(event.pointerId);
      }
      moved(event.clientX);
    },
    onPointerUp(event: PointerEvent<HTMLElement>) {
      const dragging = from.current?.dragging;
      from.current = null;
      if (dragging) dropped(event.clientX, event.clientY);
    },
    onPointerCancel() {
      from.current = null;
      ended();
    },
  };
}

function PanelResizer({ now, min, max, set }: Panels["width"]) {
  const drag = useRef<{ x: number; width: number }>(null);
  const resize = (width: number) => set(Math.round(Math.min(max, Math.max(min, width))));
  return (
    <div className="panel-resizer" role="separator" aria-orientation="vertical" aria-label="Resize the right sidebar"
      aria-valuemin={min} aria-valuemax={max} aria-valuenow={now} aria-valuetext={`${now} pixels`} tabIndex={0}
      onPointerDown={(event) => {
        if (!event.isPrimary || event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.focus();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { x: event.clientX, width: now };
      }}
      onPointerMove={(event) => {
        if (drag.current && event.currentTarget.hasPointerCapture(event.pointerId)) {
          resize(drag.current.width + drag.current.x - event.clientX);
        }
      }}
      onLostPointerCapture={() => { drag.current = null; }}
      onKeyDown={(event) => {
        const next = event.key === "ArrowLeft" ? now + 20
          : event.key === "ArrowRight" ? now - 20
          : event.key === "Home" ? min
          : event.key === "End" ? max : undefined;
        if (next === undefined) return;
        event.preventDefault();
        resize(next);
      }} />
  );
}
