// First, so the agent bridge exists before any component does.
import "./agent";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "@fontsource/atkinson-hyperlegible/400.css";
import "@fontsource/atkinson-hyperlegible/700.css";
import "@fontsource/opendyslexic/400.css";
import "@fontsource/opendyslexic/700.css";
import "./styles/index.css";
import { App } from "./App";
import { applyReadingPrefs, loadReadingPrefs } from "./reading";
import { applyAppearance, loadAppearancePrefs, ownLook, resolveActiveScheme, saveAppearancePrefs } from "./theme";

// `monday reset-appearance` started the app. A reload should not reset it again.
if (new URLSearchParams(location.search).has("reset-appearance")) {
  saveAppearancePrefs({ ...loadAppearancePrefs(), ...ownLook });
  history.replaceState(null, "", location.pathname);
}

// Apply the appearance and reading typography before the first paint. The person's own CSS follows once it is read.
const initialAppearance = loadAppearancePrefs();
applyAppearance(initialAppearance, resolveActiveScheme(initialAppearance), null);
applyReadingPrefs(loadReadingPrefs());

const root = document.getElementById("root");
if (!root) throw new Error("Missing app root");
createRoot(root).render(<StrictMode><App /></StrictMode>);
