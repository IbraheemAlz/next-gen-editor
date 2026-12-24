---
paths:
  - "ts/e2e/**"
  - "ts/playwright.config.ts"
---

# Browser tests

## Rules that stood in CLAUDE.md until 2026-12-24

- **Race-class e2e specs use the synchronous `burst` helper (issue #310).** `page.keyboard` / `page.mouse` round-trip through CDP per event — slow enough that the worker answers between two simulated inputs and the shell's mirrored state is already fresh, so a spec passes against the very race it targets (the #286 real-keyboard spec did). `ts/e2e/helpers/editor.ts` exports `burst(page, steps)`, which fires the whole sequence (`'B'` Ctrl+B, `'BTN'` Bold button, `'ENTER'`, `{ pointerdown: { x, y, shift? } }` / `{ pointerup }` on a page canvas through the real `pointer.ts`, or any other string as `insertText`) from ONE synchronous `page.evaluate`, so no engine reply can interleave; read results via `documentText` / `settle` (worker round-trips, FIFO behind the burst). Calling `__dispatch` directly is NOT a race test — it bypasses `pointer.ts` / `HiddenInput`. **A new race spec must be shown to fail** against a deliberately re-introduced deferral in the shell (e.g. `setTimeout(…, 0)` around `placeCaret`/`extendTo`/the Enter dispatch/`toggleFormat`/`cmd.toggleFormatting`); a bare delay needs a trailing keystroke queued behind it in the burst (the readback arrives too late to notice a delay on its own). Keep one slow real-input smoke per scenario, but never as the only guard. The engine ignores a stale `at` on `SPLIT_PARAGRAPH` when a selection exists, so "stale mirror" regressions of Enter surface only as shell-side deferral.
- **What the engine made of a key or a click is read with `helpers/selection.ts` (issue #699):** `toldSelection` once per answer, `expectNoSelectionTold` for a step that must do nothing. A selection told earlier is no answer: the key may never have arrived.
- **A drag that marks text begins where nothing is selected (#1239).** `documentText` and Ctrl+A leave everything
  selected, and what is selected goes along with the mouse: press an arrow key first. Either drag scrolls
  the page while it is held at the edge of the view or beyond it (#1448): end it inside the view.
- **A row of the review pane names its change by the words it changed** (`revision_id`), and the pane asks for its list
  once the typing has paused: right after typing the row there may name a change that is no more, and its buttons do
  nothing (#960). Press it with `helpers/review.ts` `decide`, or wait for its words first.
- **What a page of the whole editor looks like** (its canvases are blank in a headless screenshot) is read with `helpers/arabic.ts`: `withPictures` before the boot, then `picture` (page as PNG, e.g. the same before and after save and reopen) and `ink` (the dark shapes in a box: a word whose letters join is one shape). `type` there presses the keys of the Arabic layout.
- **The tests of a book of 300 pages (`book-*.spec.ts`) run only with `PW_BOOK=1`** (`PW_BOOK=1 pnpm exec playwright test book-`, about 20 minutes with one worker): before a release, and after a change to paging, saving, recovery or the event log.
