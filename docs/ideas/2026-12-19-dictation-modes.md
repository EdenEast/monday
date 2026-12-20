# Dictation modes: implementation plan

Status: all eight units are built and checked on Windows. Nothing is checked on Linux. What was built is described in D27 of [`docs/ARCHITECTURE.md`](../ARCHITECTURE.md), and where the two differ, D27 is right. Clickable mock: [`docs/design/prototypes/dictation-modes.html`](../design/prototypes/dictation-modes.html).

## Summary

A mode is a saved way of turning speech into text. It has a name, the apps that use it, a way of writing, a voice model and a language model. The dictate key stays the same. The app in front picks the mode.

The work is eight units in four pull requests. Each pull request leaves Monday working.

The three riskiest parts come first: how slow harnesses are, whether the change-mode key works while the dictate key is held, and whether Gemini can be run without its tools.

## Success

- Dictating in Slack uses Chat, and dictating in Outlook uses Email, with no extra key.
- Pressing the change-mode key while talking opens the list and moves down it. The whole dictation is then written in the new mode, including what was said before the change.
- The next dictation in that app goes back to the app's own mode, unless **Keep the mode I pick** is on.
- A mode can use its own voice model, and a language model on this device, in Ollama, or through Claude, Codex or Gemini.
- If a language model fails or takes too long, the words are pasted as they were heard, and the pill says so.
- After updating, dictation behaves exactly as before until the user adds a mode.

## Decisions

Decided by the user on 2026-12-19:

- The mode list opens only when asked for (option A in the mock).
- A picked mode is used once. A setting keeps it instead.
- Each mode picks its own voice model and language model. For a harness, both harness and model are picked.
- T3 Code is the reference for harnesses.
- A failed or slow language model pastes the words as heard.
- Dictation audio may stay in memory until the dictation ends. It is never written to disk.

Made while planning, and open to change:

- **Keep the mode I pick** is per app, and is forgotten when Monday quits. A lasting change belongs in the mode's app list.
- An app belongs to one mode.
- **Everyday** always exists, cannot be deleted, and has no app list. It covers every other app.
- A mode's voice model defaults to **Same as recordings**. It keeps today's behaviour after updating, and the welcome guide and model downloads keep working unchanged.
- The change-mode key is `Ctrl+Alt+S`. Monday takes it only while listening, as it does with Escape, so other apps keep it the rest of the time.
- Gemini is offered in modes only, not in meeting notes or command mode.
- New types are called `DictationMode`, because the code already calls Meetings, Dictation, People and Calendar "modes".

## Not doing

- Choosing a mode by website. A browser counts as one app for now. See "Later".
- Reading the screen, the clipboard or the selection as context. Command mode already works on selected text.
- A separate shortcut for each mode, spoken and written example pairs, or import and export.
- Modes on Android, which has no dictation into other apps.
- Several accounts for one harness, which T3 Code supports.

## Limits to accept

- **During a meeting, the meeting's voice model is used.** Dictation shares the recording's transcriber (#64), and a second loaded model would compete with it. The mode's language model still applies.
- **"Write again as…" redoes only the writing.** No audio is kept after a dictation ends.
- **Some Linux desktops do not say which app is in front.** Stock GNOME on Wayland is one. Everyday is used there, and the mode can still be changed by hand.

## The shape

### Core: what a dictation should do

A new `crates/core/src/dictation/recipe.rs` holds what the engine needs. The engine never learns about names or apps.

```rust
/// How one dictation becomes text.
pub struct Recipe {
    pub speech: SpeechModel,
    /// `None` keeps the words as heard, with the word list applied.
    pub writing: Option<Writing>,
}

pub struct Writing {
    pub task: Task,
    pub writer: Writer,
}

pub enum Task {
    Tidy(Style),
    Follow(String),
}

pub enum Writer {
    Device(CleanupModel),
    Provider { provider: Provider, thinking: Option<Thinking> },
}
```

- `Recipe` replaces `Cleanup` and `Command::UseCleanup`.
- Only the Qwen models can follow instructions. `CleanupModel::follows_instructions()` reads that from the existing `CleanupPrompt`, and settings refuse the other pairings.
- `Provider` is the type notes and command mode already use. It gains `Gemini { model }`.

### Core: when the recipe arrives

Finding the app in front can take a moment on Linux, and the microphone must not wait for it. So starting and choosing are separate:

1. `Command::StartDictation` opens the microphone at once. Speech is cut into chunks and kept.
2. `Command::UseRecipe(recipe)` says how to write it. Nothing is loaded or transcribed before the first one.
3. A later `UseRecipe` replaces it. Changing mode is therefore the same message as choosing one.
4. `Command::StopDictation` ends it. The shell always sends a recipe first, using Everyday if the desktop has not answered.

Every start still ends in exactly one `Done`, `Cancelled` or `Failed` (D22).

### Core: changing the voice model mid-dictation

Today each chunk is transcribed as it ends, then dropped. The worker will keep the chunks until the dictation ends.

- `texts` belongs to the loaded voice model. If the voice model changes, `texts` is cleared and every chunk is transcribed again.
- If only the writing changes, nothing is transcribed again.
- A new model is loaded once the choice has been still for half a second, or at stop. Moving down the list does not load every model on the way.
- Loading stays on the dictation thread. The microphone has a thread of its own (`dictation::Mic`), so nothing said meanwhile is lost. (A one-minute queue was planned and built first. The review showed that a long dictation could overflow it.)
- The old model is dropped before the new one loads, so two are never in memory.
- Kept audio is 16 kHz mono floats, about 3.8 MB per minute of speech.

### Core: writing through a provider

- The request runs on its own thread with a stop flag, and the worker keeps polling meanwhile, so Escape still works. This is how command mode's rewrite already behaves.
- `notes::Ask` gains `thinking: Option<Thinking>`. `None` leaves notes and command mode as they are.
- Tidying through a provider uses the same instructions and examples as Qwen, and the same `keeps_the_words` check. A harness that answers a dictated question is caught, and the words are kept.
- My-instructions text skips that check, because changing the words is the point.
- `DictationEvent::Done` gains the text as heard, and whether writing fell back to it. Recent dictations keep the heard text in memory for "Write again as…".

### Shell: modes in settings

`settings.json` gains:

```rust
pub struct Modes {
    pub everyday: DictationMode,
    pub others: Vec<DictationMode>,
    /// One entry per app, so an app cannot have two modes.
    pub apps: Vec<AppMode>,
    pub keep_picked: bool,
}
```

- Apps are matched with the existing `normalize_app`, and the list is edited the way `paste_apps` is.
- Model ids are kept as text, so a model this version does not know survives (D17).
- If `modes` is missing, Everyday is built from `cleanup`, `cleanup_model` and `cleanup_style`. Those three fields, their `SettingsChange` variants and their callers are then removed, including in the welcome guide.
- Going back to an older Monday after that resets cleanup to its defaults.

### Shell: choosing and changing

- `paste::target()` and `paste::focused_app()` become one call that returns the window and its app together. Asked separately, they could describe two different windows.
- The order is: the mode kept for this app, then the app's own mode, then Everyday.
- `OverlayView` gains the mode's name, the open list if any, and who receives the text. `Pill` does not change shape, so it stays `Copy`.
- The overlay window grows only while the list is open. A see-through window still blocks clicks on what is under it.

### Harnesses, following T3 Code

What carries over from `pingdotgg/t3code`:

- **A choice is harness, model and thinking level together.** Quick models on low thinking are suggested: GPT-6 Luna and Claude Haiku 5.5.
- **Status checks are passive.** They never start a session, MCP servers or a sign-in. Monday checks when the picker or settings opens, and does not poll.
- **A harness that is not ready is shown with the reason.** Monday also offers **Sign in** there.
- **"Default" is never sent as a model name.**
- **The harness only writes text.** It runs in an empty folder, with tools, hooks and MCP servers off.

| | Claude | Codex | Gemini |
|---|---|---|---|
| Command | `claude -p` | `codex exec` | `agy -p` |
| Signed in? | `claude auth status` | `codex login status` | `agy models` fails if not |
| Sign in | `claude auth login` | `codex login` | `agy login` |
| Models | short built-in list | `codex debug models`, then a built-in list | `agy models` |
| Thinking | `--effort` | `-c model_reasoning_effort=…` | part of the model id, such as `gemini-helium-low` |
| Tools off | `--tools ""` (done today) | read-only sandbox (done today), add `--ignore-user-config` | a deny-all hook plus deny rules, see unit 1 |
| Reads the user's own `AGENTS.md`? | no | yes | yes |
| Keeps a copy of the text? | no | no | yes, see unit 1 |

The model box also takes a typed name, so a new model works before Monday lists it.

`codex debug models` is a debug command and may change. A reply Monday cannot read falls back to the built-in list.

## Units

Every unit ends with `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` passing.

### Pull request 1: the engine

**Unit 1. Answer the risky questions.** No product code.

- Time the same ten dictations through S1-mini, Qwen 3.5 4B, Claude Haiku 5.5 and GPT-6 Luna, both on low thinking. Record the median and the slowest. This uses a little of the user's Claude and Codex allowance.
- Check on Windows that `Ctrl+Alt+S` fires while `Ctrl+Alt+D` is held, and that letting go of D is still noticed.
- Check that `agy -p` can take its prompt from stdin, return JSON to a schema, and be kept from using tools. The user must sign in to `agy` first.

Done. The results are in "Unit 1 results" below.

- If harnesses are too slow to enjoy, the picker says so beside them. They are not removed.
- If the key does not fire while D is held, the list opens by clicking the pill or while talking hands-free, and we pick another key.
- If `agy -p` cannot be kept from using tools, Gemini goes through its ACP server as in T3 Code. That is a larger job, so it moves to its own pull request.

**Unit 2. Recipes replace cleanup.** Add the types above and route today's settings through them. Behaviour does not change.

Done when the existing dictation and cleanup tests in `crates/core/tests/engine.rs` pass with only their setup changed.

**Unit 3. Choose and change while listening.** Split start from `UseRecipe`, keep chunks, and transcribe again when the voice model changes.

Done when engine tests with fake models show that:

- speech from before the first recipe is kept;
- a voice model change writes the whole dictation with the new model;
- a writing-only change transcribes nothing twice;
- passing over three modes quickly loads only the last one's model;
- a cancel during a load ends in one `Cancelled`;
- during a meeting, the meeting's transcriber is still the one used.

**Unit 4. Write through any model.** Add instructions for Qwen, providers for both ways of writing, the time limit and the fallback. Codex also gets `--ignore-user-config`.

- The time limit is for harnesses only: 10 seconds, plus 1 second for every 20 words heard. Models on this device have no limit, as today.
- `keeps_the_words` also refuses a reply that is far shorter than what was heard. Unit 1 found that it lets one through today.
- Codex still reads the user's `AGENTS.md`. Find a way to stop that, or tell the model to ignore it, and check with a file that asks for something obvious.

Done when tests with a fake provider cover success, failure, time-out, cancel, and a reply that answers the question instead of tidying it. One real dictation through each of Claude and Codex is checked by hand.

### Pull request 2: modes in the app

**Unit 5. Settings and choosing.** Add `Modes`, the update from old settings, app matching, and the keep setting.

Done when tests show that:

- an old settings file gives the same dictation as before;
- giving an app to one mode takes it from the other;
- deleting a mode returns its apps to Everyday;
- a picked mode lasts once, or stays for that app when kept;
- a model used by any mode cannot be deleted, and the message names the mode.

**Unit 6. The pill and the list.** Show the mode, open and move through the list, and click to choose. Add the shortcut, its entry in the Linux portal, and `monday change-mode` for desktops where the user binds keys.

Done when it is run on Windows: dictate into two apps, change mode by key and by click, and confirm that the text box keeps its cursor throughout. Linux is checked on whichever desktop is available, and the rest is reported as untested.

### Pull request 3: the screens

**Unit 7. Modes on the Dictation page.** Build the list, **Add a mode**, the editor and the model picker from the mock. Move cleanup out of Settings, and add **Keep the mode I pick** and the provider list. Point the welcome guide at Everyday.

- The editor shows no example of the result, because a model's words cannot be promised. (A "What you get" section was built, then removed.)
- Settings search still finds "Cleanup", and leads to modes.
- The editor says when a mode sends words off the device, and to whom.

Done when a new `verify/modes-ui.mjs` covers adding, editing and deleting a mode, moving an app, searching models, and a harness that is not signed in. The existing UI checks must still pass at desktop, compact and phone widths.

### Pull request 4: Gemini and second chances

**Unit 8. Gemini, and "Write again as…".** Add Gemini through `agy`, set up as unit 1 found. The picker says that Antigravity keeps a copy of the text. Add "Write again as…" to recent dictations: it writes the heard text in another mode and copies the result. It never pastes, because the original is already in the app.

Done when one real Gemini dictation works, and a test shows that a failed rewrite leaves the recent dictation unchanged.

Each pull request also updates the docs it makes out of date: a new D27 in `ARCHITECTURE.md`, with D22, D24 and D25 pointing to it, the settled decisions in `design-language.md`, and the README.

## Unit 1 results

Measured on 2026-12-19, on the user's Windows PC (24 threads, local models on the processor). Monday's own tidy prompt was used throughout.

### How long tidying takes

Ten made-up dictations of 8 to 125 words, and one of 797 words, which is about five minutes of speech.

| | Median | Slowest | 797 words |
|---|---|---|---|
| S1-mini | 0.3 s | 1.5 s | failed, words kept as heard |
| Claude Haiku 5.5, low (20 runs) | 1.5 s | 4.2 s | 6.6 s |
| Qwen 3.5 4B | 1.7 s | 8.6 s | wrong reply, see below |
| GPT-6 Luna, low (20 runs) | 3.2 s | 4.7 s | 19.1 s |
| Gemini Helium, low | 3.5 s | 5.9 s | 6.5 s |

- Harness times include starting the program. Local times do not include loading.
- Changing to Qwen 4B costs about 5 s more, to load it and read its instructions. S1-mini takes 0.4 s. Usually this happens while the user is still talking.
- Qwen slows down with length: 15 s for 200 words, 55 s for 700.
- Each 797-word time is a single run.

So harnesses are fast enough, and need no warning. A fixed 20 s limit would be wrong: Codex nearly reached it on a long dictation that was going well. Unit 4 has the new limit.

### A fault in Monday today: Qwen 4B can lose a long dictation

Given 400, 500 or 797 words, Qwen 4B replied only "I'm going to check it's ready." That is the last example in Monday's own prompt. At 200, 300, 600 and 700 words it was fine.

`keeps_the_words` lets this through, because it only asks whether the reply's words were heard, and those few were. The app would paste that sentence in place of the dictation. This does not depend on modes, so it should be fixed first, on its own.

### The change-mode key

It works. With `Ctrl+Alt+D` held, `Ctrl+Alt+S` was noticed three times out of three, and so was letting go of D, in five rounds out of five. S was claimed only after D was down, as Monday will do.

The test used `global-hotkey` 0.11.0 with simulated key presses. A real keyboard is checked in unit 6. Both shortcuts were free on this PC.

### Gemini through `agy` 1.6.1

- **Prompt on stdin: yes**, but only with `--input-format stream-json --output-format stream-json` and no `-p`. Each line is `{"event":"user","message":{"content":"…"}}`. Plain text on stdin is ignored.
- **JSON to a schema: yes, but not with tools blocked.** The reply is sent by a tool, so blocking tools makes it repeat itself and take 9 s. Use the plain reply instead, which was clean in all eleven runs.
- **Tools: on by default.** It read a file and ran a shell command without asking.
- **Tools can be blocked.** A `.agents/hooks.json` in the scratch folder, with a `PreToolUse` hook that denies `*`, stopped all six things tried: commands, reading, finding and listing files, web search and subagents. Rules in `--settings` stop files and commands only. The rule `"*"` is accepted and does nothing.
- **It keeps a copy of every request** under `~/.gemini/antigravity-cli`. `agy conversations clean --yes ID` removes the conversation, but left the transcript in `brain/ID`.
- **It reads `~/.gemini/AGENTS.md`**, so the user's coding instructions reach the dictation prompt.
- The model names in the mock are out of date. The real list comes from `agy models`.

So Gemini does not need its ACP server, and stays in unit 8.

## Risks

- **Harnesses may feel slow.** Unit 1 measured 1.5 to 3.5 seconds for a usual dictation, on one machine and one afternoon. A slow connection will be worse.
- **Gemini's tools are blocked by a hook, and hooks fail open.** If the hook breaks, `agy` can run commands again. The deny rules are the second barrier, but they do not cover web search or subagents.
- **Harness commands change.** A changed command counts as a failure, so the words are still pasted as heard.
- **Words could leave the device by surprise.** New modes copy Everyday's models, so none uses a cloud harness until the user picks it. The pill always names the recipient.
- **The overlay could take focus when it is resized or clicked.** The text would then go nowhere. Unit 6 checks this on the real app, not only in tests.
- **Long dictations with Qwen.** The prompt and reply share 4,096 tokens, and instructions use some of them. Past that, the words are pasted as heard.

## Later

- **Websites.** On Windows, UI Automation may be able to read a browser's address bar. It needs its own spike covering Chrome, Edge and Firefox. Window titles alone are too unreliable, because they show the page's name and not its address. Linux has no common way to do this.
- A shortcut for each mode, if changing by list proves slow.
