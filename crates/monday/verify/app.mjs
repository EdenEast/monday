// Launches the built app on a folder of its own and drives its real window
// over the WebView2 debugging port. Audio comes from WAV files, so no device
// is recorded.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Polls until `probe` gives something, or fails after `seconds`. */
export async function until(what, probe, seconds = 15) {
  const deadline = Date.now() + seconds * 1000;
  for (;;) {
    const value = await probe();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`timed out: ${what}`);
    await sleep(100);
  }
}

export async function launch({ exe, data, mic, system, port = 9377 }) {
  const log = path.join(path.dirname(data), "app.log");
  const out = fs.openSync(log, "a");
  const child = spawn(exe, [], {
    stdio: ["ignore", out, out],
    env: {
      ...process.env,
      MONDAY_DATA_DIR: data,
      MONDAY_REPLAY_MIC: mic,
      MONDAY_REPLAY_SYSTEM: system,
      WEBVIEW2_USER_DATA_FOLDER: path.join(path.dirname(data), "webview"),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  });
  let exited;
  child.on("exit", (code) => { exited = { code }; });
  const target = await until("the window's page", async () => {
    if (exited) throw new Error(`the app exited with ${exited.code}; see ${log}`);
    try {
      const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      return pages.find(({ type }) => type === "page");
    } catch { return undefined; }
  }, 30);
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
  const waiting = new Map();
  const consoleErrors = [];
  let id = 0;
  socket.onmessage = ({ data: text }) => {
    const message = JSON.parse(text);
    if (message.id) waiting.get(message.id)?.(message);
    if (message.method === "Runtime.exceptionThrown") consoleErrors.push(message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text);
    if (message.method === "Runtime.consoleAPICalled" && message.params.type === "error") consoleErrors.push(JSON.stringify(message.params.args.map((a) => a.value ?? a.description)));
    if (message.method === "Log.entryAdded" && message.params.entry.level === "error") consoleErrors.push(message.params.entry.text);
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const n = ++id;
    waiting.set(n, ({ result, error }) => { waiting.delete(n); error ? reject(new Error(error.message)) : resolve(result); });
    socket.send(JSON.stringify({ id: n, method, params }));
  });
  await send("Runtime.enable");
  await send("Log.enable");
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  const q = JSON.stringify;
  const app = {
    pid: child.pid,
    log,
    consoleErrors,
    send,
    evaluate,
    exited: () => exited,
    logText: () => fs.readFileSync(log, "utf8"),
    text: (selector = "body") => evaluate(`document.querySelector(${q(selector)})?.innerText ?? ""`),
    count: (selector) => evaluate(`document.querySelectorAll(${q(selector)}).length`),
    has: async (text, selector) => (await app.text(selector)).includes(text),
    /** Waits for `text` inside `selector`. */
    shows: (text, selector = "body", seconds = 15) => until(`"${text}" in ${selector}`, () => app.has(text, selector), seconds),
    /** Presses, as a mouse would, the first match that reads `text`. */
    async press(selector, text) {
      const box = await until(`${selector} ${text ?? ""}`, () => evaluate(`(() => {
        const found = [...document.querySelectorAll(${q(selector)})].find((e) => ${text === undefined} || (e.innerText || e.getAttribute("aria-label") || "").includes(${q(text ?? "")}));
        if (!found || found.disabled) return null;
        found.scrollIntoView({ block: "nearest" });
        const r = found.getBoundingClientRect();
        return r.width ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null;
      })()`));
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
        await send("Input.dispatchMouseEvent", { type, ...box, button: type === "mouseMoved" ? "none" : "left", clickCount: 1 });
      }
      await sleep(120);
    },
    /** Replaces the text of a focused-by-press field. */
    async type(selector, text) {
      await app.press(selector);
      await evaluate(`(() => {
        const el = document.querySelector(${q(selector)});
        if (typeof el.select === "function") el.select();
        else {
          const range = document.createRange();
          range.selectNodeContents(el);
          const sel = window.getSelection();
          sel.removeAllRanges();
          sel.addRange(range);
        }
      })()`);
      if (text) await send("Input.insertText", { text });
      else await app.key("Delete");
      await sleep(120);
    },
    async key(key, { code = key, modifiers = 0, keyCode = 0 } = {}) {
      const base = { key, code, modifiers, windowsVirtualKeyCode: keyCode || { Enter: 13, Escape: 27, Delete: 46, F10: 121 }[key] || 0 };
      await send("Input.dispatchKeyEvent", { type: "keyDown", ...base, ...(key === "Enter" ? { text: "\r" } : {}) });
      await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
      await sleep(120);
    },
    async shot(file) {
      const { data: png } = await send("Page.captureScreenshot", { format: "png" });
      fs.writeFileSync(file, Buffer.from(png, "base64"));
    },
    close: () => socket.close(),
    kill: () => child.kill(),
  };
  await until("the app's first render", () => app.count(".library"), 30);
  return app;
}

/** Runs a PowerShell script and returns what it prints. */
export function powershell(script) {
  return execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], { encoding: "utf8" }).trim();
}
