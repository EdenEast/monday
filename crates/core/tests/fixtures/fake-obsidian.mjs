// A stand-in for the `obsidian` command line, for tests/obsidian.rs.
//
// It answers as the real CLI did in the spike (2026-12-18): `vault=` comes
// first, failures print on stdout with exit 0, and "not running" exits 1
// with a message on stderr. `eval` runs the code against an in-memory
// Obsidian `app` (src/obsidian/fake-app.mjs) loaded from, and saved back
// to, a vault folder on disk.
//
// State lives in $FAKE_OBSIDIAN_HOME:
//   state.json        { running, active, vaults: [names] }
//   vaults/<name>/    the vault's files
//   calls.log         one line per call, as given
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fakeApp } from "../../src/obsidian/fake-app.mjs";

const home = process.env.FAKE_OBSIDIAN_HOME;
const statePath = path.join(home, "state.json");
const state = JSON.parse(fs.readFileSync(statePath, "utf8"));
let args = process.argv.slice(2);
fs.appendFileSync(path.join(home, "calls.log"), `${JSON.stringify(args)}\n`);

if (!state.running) {
  process.stderr.write("The CLI is unable to find Obsidian. Please make sure Obsidian is running and try again.\n");
  process.exit(1);
}

let vault = state.active;
if (args[0]?.startsWith("vault=")) {
  vault = args[0].slice("vault=".length);
  args = args.slice(1);
  if (!state.vaults.includes(vault)) {
    console.log("Vault not found.");
    process.exit(0);
  }
  // Naming a vault that is not open opens it in a window.
  state.active = vault;
  fs.writeFileSync(statePath, JSON.stringify(state));
}
const [command, ...rest] = args;
const options = Object.fromEntries(
  rest.map((a) => (a.includes("=") ? [a.slice(0, a.indexOf("=")), a.slice(a.indexOf("=") + 1)] : [a, true])),
);
const root = path.join(home, "vaults", vault);

function load() {
  const files = {};
  const folders = [];
  const walk = (dir, rel) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const relPath = rel ? `${rel}/${entry.name}` : entry.name;
      if (entry.isDirectory()) {
        folders.push(relPath);
        walk(path.join(dir, entry.name), relPath);
      } else {
        files[relPath] = fs.readFileSync(path.join(dir, entry.name), "utf8");
      }
    }
  };
  walk(root, "");
  const app = fakeApp(files, { vaultName: vault });
  for (const folder of folders) app.folders.add(folder);
  return app;
}

function save(app) {
  for (const folder of app.folders) fs.mkdirSync(path.join(root, folder), { recursive: true });
  for (const [rel, text] of app.files) fs.writeFileSync(path.join(root, rel), text);
}

switch (command) {
  case "version":
    console.log("1.15.1 (installer 1.14.5)");
    break;
  case "templates": {
    const dir = path.join(root, "templates");
    const names = fs.existsSync(dir) ? fs.readdirSync(dir).map((n) => n.replace(/\.md$/, "")) : [];
    console.log(names.length ? names.join("\n") : "No templates found.");
    break;
  }
  case "template:read": {
    const file = path.join(root, "templates", `${options.name}.md`);
    if (!fs.existsSync(file)) {
      console.log(`Error: Template "${options.name}" not found.`);
      break;
    }
    const text = fs.readFileSync(file, "utf8").replaceAll("{{title}}", options.title).replaceAll("{{date}}", "2026-12-18");
    process.stdout.write(text.endsWith("\n") ? text : `${text}\n`);
    break;
  }
  case "open":
    console.log(fs.existsSync(path.join(root, options.path)) ? `Opened: ${options.path}` : "Error: File not found.");
    break;
  case "eval": {
    const app = load();
    // As the real one: an async function body only if the code awaits,
    // else an expression, where `return` is refused.
    const run = options.code.includes("await")
      ? new (Object.getPrototypeOf(async () => {}).constructor)("app", "require", options.code)
      : new Function("app", "require", `return eval(${JSON.stringify(options.code)});`);
    try {
      const result = await run(app, createRequire(import.meta.url));
      save(app);
      console.log(result === undefined ? "=>" : `=> ${result}`);
    } catch (error) {
      console.log(`Error: ${error.message}`);
    }
    break;
  }
  default:
    console.log(`Error: Command "${command}" not found. Use "obsidian help" to see available commands.`);
}
