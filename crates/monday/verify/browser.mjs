import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { chromium } from "playwright";

/** Finds an installed system Chromium/Edge binary if Playwright's bundled browser is absent. */
export function findBrowserExecutable() {
  if (process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH && existsSync(process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH)) {
    return process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH;
  }
  const edge = "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe";
  if (existsSync(edge)) return edge;
  for (const bin of ["chromium", "chromium-browser", "google-chrome"]) {
    try {
      const found = execFileSync("which", [bin], { encoding: "utf8" }).trim();
      if (found && existsSync(found)) return found;
    } catch {
      // Not on PATH.
    }
  }
  return undefined;
}

export function launchBrowser() {
  const executablePath = findBrowserExecutable();
  return chromium.launch({ headless: true, ...(executablePath ? { executablePath } : {}) });
}
