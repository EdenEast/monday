// First, so the agent bridge exists before any component does.
import "./agent";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "@fontsource-variable/newsreader";
import "@fontsource/atkinson-hyperlegible/400.css";
import "@fontsource/atkinson-hyperlegible/700.css";
import "@fontsource/opendyslexic/400.css";
import "@fontsource/opendyslexic/700.css";
import "./styles/index.css";
import { App } from "./App";
import { applyReadingPrefs, loadReadingPrefs } from "./reading";
import { applyTheme, loadAppearancePrefs, resolveActiveTheme } from "./theme";

// Apply Ledger colour theme and reading typography before the first paint.
applyTheme(resolveActiveTheme(loadAppearancePrefs()));
applyReadingPrefs(loadReadingPrefs());

const root = document.getElementById("root");
if (!root) throw new Error("Missing app root");
createRoot(root).render(<StrictMode><App /></StrictMode>);
