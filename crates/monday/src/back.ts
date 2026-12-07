// Android's back gesture reaches the page through `window.__mondayBack`
// (MainActivity.kt, #52). It closes open overlays first, then returns from a
// meeting to the list at phone width, and otherwise lets Android leave the app.

const OVERLAY_SELECTOR = '[role="alertdialog"], [role="dialog"], [role="menu"]';

/** Matches the phone-width list/meeting breakpoint in styles/responsive.css. */
const PHONE_WIDTH = "(max-width: 640px)";

declare global {
  interface Window {
    __mondayBack?: () => boolean;
  }
}

function isVisible(element: Element): boolean {
  if (element.getClientRects().length === 0) return false;
  const style = window.getComputedStyle(element);
  return style.display !== "none" && style.visibility !== "hidden";
}

/**
 * Handles one Android back gesture. Returns `true` when the page consumed it,
 * or `false` when Android should handle it (leaving the app from the list).
 */
export function handleBack(canReturnToList: boolean, returnToList: () => void): boolean {
  const hasOverlay = Array.from(document.querySelectorAll(OVERLAY_SELECTOR)).some(isVisible);
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  (document.activeElement ?? document).dispatchEvent(escape);
  if (hasOverlay || escape.defaultPrevented) {
    return true;
  }
  if (canReturnToList && window.matchMedia(PHONE_WIDTH).matches) {
    returnToList();
    return true;
  }
  return false;
}
