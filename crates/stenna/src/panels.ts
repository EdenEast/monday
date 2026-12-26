// Where a meeting's supporting panels sit on a wide screen, and which of them
// can be seen. The modes themselves never move.
import type { Frame, Pane, Panel } from "./shell";

export type Side = "left" | "right";

export type PanelPrefs = {
  /** The left sidebar is open, and the right one. */
  left: boolean;
  right: boolean;
  side: Record<Panel, Side>;
  /** Which of two panels on one side is in front. */
  front: Panel;
  /** The right sidebar's width in px. `null` fits it to the window. */
  width: number | null;
};

export const defaultPanels: PanelPrefs = {
  left: true, right: true, side: { transcript: "right", speakers: "right" }, front: "transcript", width: null,
};

const storageKey = "stenna.panels.v1";

export function loadPanels(): PanelPrefs {
  try {
    const saved = JSON.parse(localStorage.getItem(storageKey) ?? "null") as Partial<PanelPrefs> | null;
    if (!saved || typeof saved !== "object") return defaultPanels;
    const side = (panel: Panel): Side => (saved.side?.[panel] === "left" ? "left" : "right");
    return {
      left: saved.left !== false,
      right: saved.right !== false,
      side: { transcript: side("transcript"), speakers: side("speakers") },
      front: saved.front === "speakers" ? "speakers" : "transcript",
      width: typeof saved.width === "number" && Number.isFinite(saved.width) ? saved.width : null,
    };
  } catch {
    return defaultPanels;
  }
}

export function savePanels(prefs: PanelPrefs) {
  try {
    localStorage.setItem(storageKey, JSON.stringify(prefs));
  } catch {
    // Remembering the panels is a convenience.
  }
}

export type PanelView = {
  /** The panels this meeting has. */
  has: readonly Panel[];
  /** The ones that can be seen. */
  shown: readonly Panel[];
  /** The panels sharing a side with `panel`, itself included, in a fixed order. They are its tabs. */
  tabs: (panel: Panel) => readonly Panel[];
};

export function viewPanels(has: readonly Panel[], prefs: PanelPrefs, { layout }: Frame, pane: Pane): PanelView {
  const tabs = (panel: Panel) => (layout === "wide" ? has.filter((other) => prefs.side[other] === prefs.side[panel]) : has);
  if (layout !== "wide") {
    const wanted = pane === "transcript" || pane === "speakers" ? pane : undefined;
    return { has, tabs, shown: wanted ? [has.includes(wanted) ? wanted : has[0]] : [] };
  }
  const shown = has.filter((panel) => {
    const together = tabs(panel);
    const front = together.includes(prefs.front) ? prefs.front : together[0];
    return prefs[prefs.side[panel]] && panel === front;
  });
  return { has, tabs, shown };
}
