# Browser tests

Nothing is published before all of these pass, so a test here may not depend on luck or on the speed of the machine, and it must fail when what it is about is broken.

## Waiting: for the thing itself, never for some time
- After a key, a click or a `__dispatch`: `settle(page)`. It is a round trip to the engine and two frames; text, caret, mirror and overlays are then the new ones. What the shell sends when it has an answer (its picture list, the tick of a check box) comes one `settle` later (`clickRect` does it). `answered(page)` is the round trip alone, for a walk over many keys that asks only the engine.
- What the shell does in its own time (it reads a file or the clipboard first) is awaited by its answer: `openFile`, `saveFile`, `downloaded` (`helpers/files.ts`), `firePaste` (`clipboard.ts`), anything else `replyTo(page, ['COMMAND'], act)`. A text the old document showed too proves nothing.
- A copy or a cut is `copied(page, act)` (`helpers/clipboard.ts`): it answers what this one put on the clipboard. The clipboard outlives a test, and what the test before copied is still there. `clipboardText` / `clipboardFlavours` only look, and are polled; reading the clipboard by hand fails when the copy lands in the middle.
- The crash journal (`helpers/event-log.ts`): `eventLog` reads it with everything done so far in it, `snapshotted` and `hurryWorker` spare the seconds of the idle snapshot and of the retries, `failWrites` breaks the disk, `crash` traps the engine.
- A timer of the page: `page.clock.install()` before it starts, then `page.clock.runFor(ms)`.
- A control of the ribbon is reached through its tab: `await ribbonTool(page, 'Layout', 'Margins')` opens the tab, and what the control is folded into in a narrow window; `openTab` for several of one tab (`.claude/rules/ribbon.md`). Ask again before each click: a folded group closes behind the last one. The test browser has a wide interface font on every machine (`fonts.conf`), so more folds away here than in your own window.
- Before "it did not scroll": `viewAtRest`. A toolbar button needs no wait behind a key or a click: it acts where the engine is (#964).
- How long something takes is measured in `tools/perf`, never here.

## Proving
- "Nothing happens" needs a place where the fault would show: a click that must not scroll goes to the edge of the view, a menu that must stay open gets the second in which it used to close.
- An `expect` that already held before the action passes at once and says nothing about it: `settle` first, or look at something that changes.
- "No message came" is `expectNoMessage` (`helpers/messages.ts`). A toast leaves by itself after four seconds; `toHaveCount(0)` waits for that and passes.
- A check that something is gone needs its right name: `tools/lib/spec-selectors.test.mjs` finds classes and attributes that the product writes nowhere.
- See a new test fail once: break the behaviour on purpose, not the test.
- Two inputs with no answer between them: `burst`. The real keyboard and mouse are too slow for a race.
- `PW_SLOW_ENGINE=200 pnpm exec playwright test <spec>` lets the engine answer every command 200 ms later. A spec is right when it passes at 0 and at 200.
- One boot can carry several checks of one document; each test still starts from its own page.
- Many positions are one call (`caretRectsAt`), not one round trip each.

## Running
- `pnpm exec playwright test` from `ts/`, with the memory cap of the root `CLAUDE.md`. It builds the editor first (`e2e-server.mjs`, two seconds) and tests that bundle: a change made while it runs is seen by the next run.
- `--workers=4` runs four files side by side: tests share nothing, a test of the telemetry has its own `telemetryBox`.
- Ports are free ones, found and checked (`tools/lib/port.mjs`); `PW_PORT` / `PW_TELEMETRY_PORT` are orders, `PW_REUSE_SERVER=1` uses the server that runs there.
- `pnpm run tsc` checks these files too (`tsconfig.json` here).
