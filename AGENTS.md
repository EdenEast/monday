# Agent guide

Stenna is a local-first meeting recorder and dictation app. Rust core, Tauri app, React page.

## Rules

- `stenna-core` never depends on a UI library or an async runtime.
- The page passes ids, never file paths. Rust handles files, dialogs and the network.
- Do not edit `crates/stenna/src/bindings.ts`. `cargo test` in `crates/stenna/src-tauri` generates it.
- Run the checks in [development.md](docs/dev/development.md#checks) for the crates you touched.

## Keeping docs in sync

- `docs/user/` is for people using Stenna. Write plain, short sentences. No code internals.
- `docs/user/` is published as a website with VitePress. Link only to pages inside it. Use full GitHub URLs for anything else in the repository.
- List every page of `docs/user/` in the sidebar in `docs/.vitepress/config.mts`, and on the home page, `docs/user/index.md`.
- `docs/dev/` is for people and agents working on Stenna.
- Code comments cite decisions as `ARCHITECTURE Dn`. When a change alters a decision, update it in `docs/dev/ARCHITECTURE.md` in the same change. Never renumber decisions.
- When a change alters what users see, update the user guide page for it.
- Keep plans, prototypes and mockups out of the repository. Settled outcomes go into ARCHITECTURE.md or the design language.
