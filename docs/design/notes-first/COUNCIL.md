# Notes-first design council

## Version baseline

V1 is preserved in [v1/index.html](v1/index.html), with its original README and verification script. Its SHA-256 is `7BD751E9A2178879BF7A25628108AF0BB2B6180CB975EC11AC6D9C67A0207EDC`, matching the approved original. All four offline verification widths passed after copying: 1260, 728, 390, 320.

## Review agreement

Target: each independent reviewer scores the interactive prototype at least 9/10. Scores are subjective design assessments, not a production-readiness guarantee. Preserve the user's approved default-Obsidian-inspired notes-first direction and full app scope. Audio and transcription remain simulated.

Reviewers are read-only and run together. Wait for every review before editing. Design revisions belong to GPT 6.3 Astra in a separate V2 directory; V1 remains unchanged. The parent owns this review record. Do not expand production scope or add low-value tests to chase scores.

## Round 1

- Claude Opus 5.5, medium effort: **7.5/10**. Supports the direction. Blockers: reading preferences omit transcript/font/width; meeting titles stop being editable after recording; active dictation has no global status; narrow recording controls hide state words; dictation reuse overwrites text and history clear has no undo; major settings sections are absent or non-interactive. Also flags Escape/focus handling, title-only search with empty results, static live transcript, missing semantic selection state and fixed direct-open frame height. Visual review covered opening meeting in dark theme at three widths; other screens/light theme evaluated through probes, not visual inspection. Reviewer reran the four-width checks successfully. Full report received in the parent conversation.
- GPT 6.2 Sol, medium effort: **8/10**. Confirms the visual direction and continuous note workflow. Priorities: explicit Recording/Paused words and distinct paused appearance on mobile; player visible within short standalone viewports; restore focus to panel opener on dismissal and to review title after Stop. Also remove transcript-only instruction from Speakers; consider upcoming/past calendar grouping. Reviewer inspected rendered previews from 320 to 1260 and reran all four offline widths. V1 README verification command points to parent rather than frozen suite; document the frozen command in this record without changing the approved V1 snapshot. Full report received in parent conversation.
- Gemini 4 Neon, medium thought level: **7.5/10**. Confirms visual direction. Additional verified findings: 88 waveform bars collapse at 320px; player/panel footer borders differ by 34px; active recording removes page/meeting context; inconsistent calendar/sidebar date grouping; missing input label association and semantic navigation/toggle states; search query resets on rerender. Requests reading measure/font controls, heading semantics, stronger interactive borders, mobile touch targets. Simulation/reload reset excluded from scoring. Full report received in parent conversation.

### Confirmed V2 brief

Keep the approved direction. Astra owns only `v2/` design files. Address shared blockers first: global labelled capture status with meeting/page context; standalone short-viewport layout and stable player; safe focus restoration; full reading preferences affecting notes and transcript; title editing in every phase; non-destructive dictation reuse and undoable history clear; useful local settings coverage. Also fix responsive waveform, footer alignment, calendar grouping, semantic controls/headings, search state and empty results, and transcript-only panel instructions. Add proportionate behavior checks and visually inspect key states in both themes. No production or V1 edits. Frozen V1 check command is `node docs/design/notes-first/v1/verify.cjs` with the environment settings in its README.

Next: validate findings, give confirmed design fixes to Astra, verify V2, and request a fresh council round. No production code, commit, or PR is in scope.

## Round 2 — V2

Astra delivered `v2/index.html`, README and offline verification. Parent reran all five viewport checks successfully: 1260×960, 728×780, 390×840, 320×680, 390×640. V1 SHA-256 remains unchanged.

Fresh read-only reviews launched with the same three models at medium effort. All scores pending. Reviewers were explicitly asked to assess an introduced tradeoff: V2 makes meeting recording and dictation mutually exclusive, while V1 offered inclusion of dictation during a meeting. The user has not approved removing an existing capability; review should verify source behavior and preserve capability where required.

- Claude Opus 5.5: **8.5/10**. All round-1 blockers resolved with five-width tests and visual inspections in both themes. Sole blocker: V2 removes shipped concurrent meeting/dictation support (ARCHITECTURE.md, Dictation.tsx, Recording.tsx and SettingsDialog.tsx confirm existing capability). Restore independently labelled meeting/dictation controls, the off-by-default inclusion setting and call-app mute explanation; finishing dictation from a meeting should preserve location. Label included dictated lines. Starting a meeting may cancel standalone dictation as shipped app does. Replace the test requiring absence of dictation during paused meeting with an overlap flow. Optional Cancel/Escape and duplicate sample-transcript label polish. Reviewer expects 9 after restoring capability without regressions.
- GPT 6.2 Sol: **8.5/10**. Confirms resolved round-1 issues, tests in all five V2 viewports and both themes. Blockers: restore concurrent dictation and inclusion setting; retain active meeting title at 320px (second strip line is acceptable); move focus into destination after mobile navigation and Start; selecting transcript quote on mobile must lead to usable playback rather than leaving player inert behind drawer. Also distinguish section selection from meeting selection instead of two aria-current=page markers in one landmark. Replace exclusive-capture test and avoid manually closing quote drawer in the check, which masks handoff issue. No edits by reviewer.
- Gemini 4 Neon: **8/10**. Visual design reads as 9, but concurrent dictation removal, html_preview flow height collapsing to16px, and settings/accessibility name mismatches block9. Preview fix: enable standalone fixed viewport mode only for file protocol (or explicit direct mode), keep preview in flow. Associate settings visible labels with controls, unique history reuse names, distinct navigation selection semantics. Verified five offline sizes and both themes. Minor optional waveform threshold and heading alignment polish.

### V3 brief

Restore shipped overlapping meeting/dictation behavior and opt-in inclusion default off, explain call app is not muted, and label included dictated lines. Keep separate controls and visible recording title even at320px. Starting meeting cancels standalone dictation as engine does. Finishing dictation must preserve meeting location. Improve navigation/Start focus and mobile transcript selection-to-playback handoff. Fix preview flow sizing, settings label associations, distinct reuse names and navigation semantics. Parent validated existing behavior in source; no feature deletion approved. Astra owns only new v3 files; preserve earlier versions. Fresh three-member review follows verification.

## Round 3 — V3

Astra delivered V3 in three new files. Parent independently reran all five viewport checks successfully. V1 hash remains unchanged. Restored concurrent dictation, off-by-default inclusion, independent capture controls and mobile handoffs. Inclusion is intentionally simulated at Finish rather than as partial audio.

Fresh read-only reviews launched, same models and medium effort:

- Claude Opus 5.5: **9/10**, no blockers. Verified restored concurrent capture, default-off labelled inclusion, call-app explanation, 320px title, focus/playback handoffs, settings/nav semantics and preview height786 with clean console. Reran all five viewports; inspected desktop/mobile both themes and separate keyboard flow; V1 hash unchanged. Optional nonblocking: wrapping long mobile meeting titles and current-state-first inclusion copy. Score applies to prototype within simulation limits.
- GPT 6.2 Sol: **9/10**, no blockers within prototype scope. Verified overlapping capture, inclusion default off/on and paused/after-Stop behavior, note/focus preservation,320px meeting title and quote-to-usable-playback handoff. Reran five sizes, inspected both themes and checked iframe heights740/770. Nonblocking: timed sample transcript/search-results refresh can drop focus from a sidebar result at728px; one repeated overflow assertion is redundant. No files changed by reviewer.
- Gemini 4 Neon: **9/10**, no concrete blockers. Verified five offline viewports, both-theme visuals, preview heights786/756 with clean consoles, concurrent capture edge cases, labels, navigation semantics and unchanged V1 hash. Optional nonblocking: expose current playback speed in accessible name; very long mobile title inputs clip; inline settings link touch target adds paragraph spacing. No files modified by reviewer.

## Final outcome

Target met after three rounds. V3 is the reviewed candidate; V1 and V2 remain preserved. No further mockup edits were made after the final reviews.

| Reviewer | V1 / Round 1 | V2 / Round 2 | V3 / Round 3 |
| --- | --- | --- | --- |
| Claude Opus 5.5 | 7.5/10 | 8.5/10 | 9/10 |
| GPT 6.2 Sol | 8/10 | 8.5/10 | 9/10 |
| Gemini 4 Neon | 7.5/10 | 8/10 | 9/10 |

All design implementations and revisions were performed by GPT 6.3 Astra. Parent reran the five V3 viewport checks successfully. Scores assess design and interaction within the documented simulation limits, not production readiness or full accessibility compliance. Production code is unchanged. Nonblocking findings above remain recorded for future implementation decisions rather than expanding this prototype review.

## V5 council — ribbon and dictation overlay

V4 introduced dockable tabs and category-left settings. V5 moves the left-pane toggle to the top ribbon slot, puts the logo below Settings, and adds the interactive dictation pill. Parent reran all five V5 viewport checks successfully. Fresh read-only council uses the same three models at medium effort. Preserve V5 until all reviewers finish; Astra implements confirmed revisions.

- Claude Opus 5.5: **8.7/10**. Blocker: repeated Finish can activate the newly focused/repositioned processing Cancel control, losing dictation (double Enter at desktop/mobile, double-click at320px). Requests guarding accidental activation during transition while keeping deliberate Escape cancellation. Minor: processing completion after navigation drops heading focus and lacks visible feedback. Existing test pins processing Cancel focus; replace with repeated-Finish text-preservation check. Reviewer verified five sizes and independent probes in both themes. Ribbon placement, docking, concurrent capture and settings otherwise work well.
- GPT 6.2 Sol: **8.5/10**. Blockers: desktop pill is positioned18px below draft, reads inline instead of floating host overlay; Escape during concurrent capture moves note caret to end (Alpha bravo caret after A then Escape then X yields Alpha bravoX). Reproduced desktop and mobile. Completion preserved multiline caret; cancellation preserves draft/history. Docking and settings work. Five viewport checks passed and both themes inspected. Theme cancellation check repeats without asserting theme; no deduction. No files edited.
- Gemini 4 Neon: **9/10**, no blockers. Verified ribbon order, docking, all pill states and concurrent capture across desktop/mobile/short windows and both themes. Strong pill contrast, no errors/external requests/overflow. Optional test duplication and bottom ribbon spacing. This does not negate Opus's repeat-Finish bug or Sol's Escape caret reproduction, which require fixes.

### V6 revision

All V5 reviewers finished. Astra to preserve V5 and create V6: prevent repeated Finish becoming unintended Cancel, preserve note caret on Escape, keep heading focus and visible feedback on asynchronous completion, make desktop pill visibly float over sample host app. Fresh three-member council follows verification.

## V6 council

Parent reran all five baseline viewport checks successfully. Fresh read-only reviews use the same three models at medium effort. Per user preference, any further implementation delegates must use Opus5.5, not Astra.

- Claude Opus5.5: **8.8/10**. All four V5 fixes confirmed, including real double-activation tests. One blocker: Escape cancellation preserves only note selection; title/search/mail draft can lose caret or send subsequent typing into note. Reproduced desktop/mobile. Suggested reuse existing renderSpeech cancellation path for every focused editable field, which already preserves input/textarea selection. Add title to existing Escape behavior loop. Fullapp docking/settings/concurrent capture checks pass; no files modified.
- GPT6.2 Sol: **9/10**, no blockers in tested scope. Verified doubleFinish inserts once, deliberate cancel still works, note caret and forward/backward multiline selection, destination heading/visible feedback, desktop floating pill and mobile adaptation in both themes. Five bundled viewport runs and independent capture inclusion probes passed with no errors/external requests. This review did not invalidate Opus's separately reproduced title/search/mail Escape issue. Minor test overlap, no deduction; no files changed.
- Gemini4 Neon: **9.2/10**. Confirms V5 fixes and regression checks; independently confirms title Escape focus moves to note, classifies nonblocking. Five viewport runs clean, preview framing correct, both-theme geometry/contrast probes. No edits. Round outcome8.8/9/9.2: restore all editable-field focus/selection with Opus5.5 in preserved V7 before fresh council.

## V7 council

Opus5.5 implemented focused cancellation fix for all editable fields with selection direction and scroll preservation. Parent independently reran all five viewport checks successfully. Earlier versions unchanged. Fresh read-only reviews launched at medium effort; Opus, Sol and Gemini scores pending. No edits while reviews run. Possible native undo reset from redraw is unverified, not a completion claim.

- Claude Opus5.5: **9.2/10**, no blockers. Independent four-width listening/processing probes confirm title/search/mail typing, selection direction/scroll and cancellation of late insertion; Escape precedence and regression checks pass. Both-theme visual inspection clean. Verified native undo resets on redraw in title/mail/note, also present inV6; nonblocking prototype limitation. Production must retain live editing nodes/undo history. Sol and Gemini pending.

- GPT6.2 Sol: **no score**. Run failed due to usage limit after five viewport checks passed. Do not count as completed approval or substitute models without user agreement.
- Gemini4 Neon: **9.3/10**, no blockers. Verified editable focus/selection/scroll, Escape order, pill/docking/capture regression and both-theme layout. Confirms native undo reset as nonblocking prototype limitation. Optional handled-Escape preventDefault improvement.

## V8 user correction

User requests main panel be fixed, not movable tabs, and sidebars reflect selected mode (Dictation must not show meetings). Opus5.5 implementing V8 in new directory: fixed ribbon modes, contextual sidebars, only relevant supporting panels movable left/right. Preserve earlier versions and all recording/dictation/settings behaviors. V8 not yet council reviewed. V7 did not receive three completed scores because Sol hit usage limit.

## V11 desktop and mobile council

User requested deliberate Obsidian-inspired mobile alongside desktop and confirmed swipe right opens left sidebar, swipe left opens right panel. V11 implements this; bottom mode tabs remain. Reviewers instructed not to run parallel browser suites or load tests following CPU incident. Implementation reports bounded sequential suite passed and cleanup verified; unresolved728px comparison remains unproven.

- Opus5.5: **desktop9/10, mobile8.8/10**. Source-traced blocker: Back entries omit playback position, causing lost/out-of-range position after speaker/person/meeting navigation. Save and restore position with one existing-flow assertion. Also fix large-phone956×440 classification currently crossing950 desktop cutoff. Documentation should explicitly acknowledge missing728 verification and unresolved parity. Evidence: source, supplied screenshot, build --check only; not live reproduction. Sol and Gemini pending. Preserve V11 until all reviews finish, then validate findings and assign minimal fixes to Opus5.5.
- GPT6.2 Sol: **desktop9/10 (wide reviewed layout), mobile8.5/10**. Source-traced landscape blocker: CSS hides expand action but actual button action is below; visible move-below control changes label without moving panel below in landscape. Fix actual behavior or hide unsupported control consistently; add targeted landscape assertion. README conflicts on finger-following vs release-on-lift; correct description. Supplied screenshot/source/build inspected; suite pass and cleanup remain implementer-reported. No files changed. Gemini pending.
- Gemini4 Neon: **desktop8.8/10, mobile8.5/10, overall8.6/10**. Confirms landscape selector bug and compact728 verification gap. Source/screenshot review only; no runtime suite. Optional clarify sheet snap behavior and Firefox viewer touch-constructor limitation. Round complete. Opus5.5 to validate/fix Back position, landscape control/classification, docs and bounded compactdesktop behavior proof in V12, preserving V11. No stress/load, fanout or screenshot nondeterminism experiments.

## V12 lightweight design council

After user challenged excessive mockup verification, no parent suite reruns were performed. Reviews used source, supplied renders and reported implementation evidence, limited previews only.

- Opus5.5: desktop9/10, mobile9/10. No material design blockers.
- GPT6.2 Sol: desktop9/10, mobile8.5/10. Short landscape844×390 opening Transcript shows active quote header but text below scrollboundary; active quote should be scrolled into view.
- Gemini4 Neon: desktop9/10, mobile9/10. No material blockers; minor border/hint/task alignment preferences.

V13 assigned to Opus5.5 for ONLY active quote visibility. No broad suite/matrix/pixel comparison; one bounded targeted browser check plus minimal visual sanity. Preserve intentional panel browsing, note scroll and focus. Fresh lightweight review follows.

## V13 final desktop and mobile design review

Target met. All three reviewers inspected the focused source diff, README and supplied desktop/portrait/short-landscape screenshots. No reviewer ran browser suites or scripts. The implementation supplied one bounded targeted check; the full V12 suite was not rerun.

| Reviewer | Desktop | Mobile | Material blockers |
| --- | --- | --- | --- |
| Claude Opus5.5 | 9/10 | 9/10 | None |
| GPT6.2 Sol | 9/10 | 9/10 | None |
| Gemini4 Neon | 9/10 | 9/10 | None |

Sol confirmed its V12 active-quote visibility blocker is resolved. V13 is the final reviewed design candidate; earlier versions remain preserved. Stop mockup review/verification here. Production code is unchanged.

Scores apply to a simulated design mockup, not production readiness. Known limits: native undo resets on redraw; no real-phone/Safari validation; rotating an already-open transcript can hide the quote until reopened; taller-than-panel quotes untested. V13 targeted evidence covers dark theme and mouse input. No claim of historical V8 pixel parity. These were accepted as nonblocking prototype limits.
