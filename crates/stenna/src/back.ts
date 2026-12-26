// Android's back gesture reaches the page through `window.__stennaBack`
// (MainActivity.kt). It closes open overlays first, then a drawer, then goes
// back along the links followed, and otherwise lets Android leave the app.

const OVERLAY_SELECTOR = '[role="alertdialog"], [role="dialog"], [role="menu"]';

declare global {
  interface Window {
    __stennaBack?: () => boolean;
  }
}

function isVisible(element: Element): boolean {
  if (element.getClientRects().length === 0) return false;
  const style = window.getComputedStyle(element);
  return style.display !== "none" && style.visibility !== "hidden";
}

/**
 * Handles one Android back gesture. Returns `true` when the page consumed it,
 * or `false` when Android should handle it (leaving the app).
 */
export function handleBack(stepBack: () => boolean): boolean {
  const hasOverlay = Array.from(document.querySelectorAll(OVERLAY_SELECTOR)).some(isVisible);
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  (document.activeElement ?? document).dispatchEvent(escape);
  return hasOverlay || escape.defaultPrevented || stepBack();
}
