// A stand-in for the parts of Obsidian's `app` that note.js uses, kept in
// memory. Shared by note.test.mjs and the fake `obsidian` command the Rust
// end-to-end test runs (crates/core/tests/fixtures/fake-obsidian.mjs).

// Frontmatter as Obsidian would parse it, for this test's simple YAML:
// `key: value` lines (values JSON or bare) and `key:` followed by `  - item`.
export function parseFm(text) {
  if (!text.startsWith("---\n")) return null;
  const end = text.indexOf("\n---\n", 3);
  if (end < 0) return null;
  const fm = {};
  let list = null;
  for (const line of text.slice(4, end).split("\n")) {
    const item = /^ {2}- (.*)$/.exec(line);
    if (item && list) {
      fm[list].push(value(item[1]));
      continue;
    }
    const m = /^([^:]+):\s*(.*)$/.exec(line);
    if (!m) continue;
    if (m[2] === "") {
      fm[m[1]] = [];
      list = m[1];
    } else {
      fm[m[1]] = value(m[2]);
      list = null;
    }
  }
  return fm;
}
const value = (v) => (v.startsWith('"') ? JSON.parse(v) : v);
export function writeFm(fm, body) {
  const lines = [];
  for (const [k, v] of Object.entries(fm)) {
    if (Array.isArray(v)) {
      lines.push(`${k}:`);
      for (const i of v) lines.push(`  - ${JSON.stringify(i)}`);
    } else lines.push(`${k}: ${JSON.stringify(v)}`);
  }
  return `---\n${lines.join("\n")}\n---\n${body}`;
}
export function bodyOf(text) {
  if (!text.startsWith("---\n")) return text;
  const end = text.indexOf("\n---\n", 3);
  return end < 0 ? text : text.slice(end + 5);
}

// File names ignore case, as on Windows and macOS: a file or folder that
// differs from an existing one only in case cannot be made.
export function fakeApp(files = {}, { dailyNotes = null, vaultName = "Work", folders: made = [] } = {}) {
  const store = new Map(Object.entries(files));
  const folders = new Set(made);
  const file = (path) => ({ path, extension: path.split(".").pop() });
  const taken = (p) =>
    [...store.keys(), ...folders].some((q) => q.toLowerCase() === p.toLowerCase());
  const app = {
    files: store,
    folders,
    vault: {
      configDir: ".obsidian",
      getName: () => vaultName,
      getAbstractFileByPath: (p) => (store.has(p) ? file(p) : folders.has(p) ? { path: p } : null),
      getMarkdownFiles: () => [...store.keys()].filter((p) => p.endsWith(".md")).map(file),
      getAllLoadedFiles: () => [...[...store.keys()].map(file), ...[...folders].map((path) => ({ path }))],
      read: async (f) => store.get(f.path),
      create: async (p, text) => {
        if (taken(p)) throw new Error("File already exists.");
        const parent = p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "";
        if (parent && !folders.has(parent)) throw new Error("ENOENT");
        store.set(p, text);
        return file(p);
      },
      createFolder: async (p) => {
        if (taken(p)) throw new Error("Folder already exists.");
        folders.add(p);
      },
      process: async (f, fn) => {
        const next = fn(store.get(f.path));
        store.set(f.path, next);
        return next;
      },
      adapter: {
        exists: async (p) => p === ".obsidian/daily-notes.json" && dailyNotes !== null,
        read: async () => JSON.stringify(dailyNotes),
      },
    },
    metadataCache: {
      getFileCache: (f) => {
        const text = store.get(f.path);
        return text === undefined ? null : { frontmatter: parseFm(text) ?? undefined };
      },
    },
    fileManager: {
      processFrontMatter: async (f, fn) => {
        const text = store.get(f.path);
        const fm = parseFm(text) ?? {};
        fn(fm);
        store.set(f.path, writeFm(fm, bodyOf(text)));
      },
    },
  };
  return app;
}

// Obsidian's moment, for the subset these tests use.
globalThis.moment = (day) => ({
  format: (fmt) => {
    const [y, m, d] = day.split("-");
    return fmt.replace("YYYY", y).replace("MM", m).replace("DD", d);
  },
});
