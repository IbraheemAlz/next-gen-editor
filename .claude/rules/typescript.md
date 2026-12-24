---
description: TypeScript + worker + browser conventions.
paths:
  - "ts/**/*.ts"
  - "ts/**/*.tsx"
  - "ts/**/*.html"
  - "tools/**/*.mjs"
  - "ts/tsconfig.json"
  - "ts/vite.config.ts"
  - "packages/**/*.ts"
  - "packages/**/*.tsx"
---

> **Companion rule.** When touching `packages/**` or `ts/src/sdk-bridge.tsx`,
> also load `.claude/rules/sdk-architecture.md` — that file owns the
> Monaco Standard + `.nge-*` CSS + Honest UX discipline. This file
> stays focused on TS / worker / browser plumbing.

# TypeScript / browser rules

## Config
- TS strict + `noUncheckedIndexedAccess` + `noImplicitOverride` + `exactOptionalPropertyTypes`.
- `target: ES2024`, `module: ESNext`, `moduleResolution: Bundler`.
- `jsx: "preserve"` + `jsxImportSource: "solid-js"` — the shell is Solid.js, NOT React. Default to `createSignal` / `createEffect` / `onCleanup` / `<Show>` / `<For>` / `<Portal>`; React `useState` / `useEffect` / `useRef` patterns are wrong here.
- `types: ["node", "vite/client"]` — `vite.config.ts` uses `node:path`.
- **`packages/core/`** + **`packages/ui/`** carry their own per-package `tsconfig.json` and `package.json`; the root `pnpm-workspace.yaml` globs them in. Run `pnpm -r tsc` for a workspace-wide type-check.
- Inter-package deps use `workspace:*` (see `ts/package.json` for `@nge/core` + `@nge/ui` consumption).

## Unit tests (issue #332)
- `vitest` (node environment, `fake-indexeddb`, no jsdom/happy-dom), run with `pnpm -r test`; tests are `src/**/*.test.ts` beside the module, config in the root `vitest.shared.ts` + a per-package `vitest.config.ts`.
- A module you want to unit-test must not touch the DOM at import time. Stub what it reads off `globalThis` (`Worker`, `location`, `indexedDB` + `IDBKeyRange` — `vi.stubGlobal`, `vi.stubEnv('DEV', false)`) inside the test, not globally.
- `engine.worker.ts` imports the wasm engine and is not loadable under vitest: put new pure decisions (schedules, scoring, state folds) in their own module and import them from the worker (issue #438: `checkpoint-retry.ts` — snapshot/journal retry machines with an injectable `Timers` + writers; `snapshot-flow.ts` — `takeSnapshot`'s decisions; `recovery-plan.ts` — the #268 candidate ranking + journal-gap count). The worker only wires them to `setTimeout`, IndexedDB and `postMessage`.
- **No wait in the worker goes round on promises alone** (`do { await … } while (flag)`): a flag that a timer or a
  message clears is never cleared then, and the worker hears nothing any more, no key and no save. Wait for the promise
  of the work itself (`canvas-repaint.ts`, issue #1179). A spec that "runs out of time" with the worker at full load is
  such a loop until its stack says otherwise (`Debugger.pause` on the worker, through `Target.sendMessageToTarget`).
- Reactive code (`createEffect` / `createMemo`) needs Solid's browser build: the vitest configs spread `solidBrowserVite` from `vitest.shared.ts` (`browser` condition on `resolve` AND `ssr.resolve`, Solid inlined). Without it effects silently never run.
- `package.json` pins `packageManager` (pnpm); CI's `pnpm/action-setup` has no `version:` input and reads that pin.
- Prefer a unit test over a Playwright spec for pure-TS behaviour; keep e2e for what needs the browser + wasm engine. `pnpm -r tsc` also type-checks the test files.

## tsify-next interop
- `Option<T>` in Rust → `T | undefined` in `.d.ts`. **Pass `undefined`, not `null`** from TS.
- `Vec<u8>` with `#[serde(with = "serde_bytes")]` + `#[tsify(type = "Uint8Array")]` → pass `Uint8Array` directly. Without `serde_bytes`, decoder demands a number-array and balks at `Uint8Array`.

## Worker boot
- `wasm-pack --target web` output. `init({ module_or_path: new URL('../../crates/engine-wasm/pkg/engine_wasm_bg.wasm', import.meta.url) })`.
- `OffscreenCanvas` transferred via `canvas.transferControlToOffscreen()` exactly once at INIT; included in `postMessage` `transfer` list.
- `crossOriginIsolated === true` is an invariant; warn if false.

## RPC channel
- Worker handles two top-level message kinds: `INIT` (one-shot setup) and `COMMAND` (issued by main after init).
- Main side: Promise-based `dispatch(cmd) → Event` with `{ type: 'COMMAND', id, cmd }` requests + `{ type: 'COMMAND_RESULT', id, event }` replies. Track `pending` map by id.
- Expose `window.__dispatch` for Playwright test hooks via `installDevHook` (`ts/src/dev-hooks.ts`, issue #340) - never an unconditional `window.__x = ...` for an engine handle. Also `window.__paintIdle` and `window.__engineReady`.

## Vite config
- `server.fs.allow` must include the workspace root so the worker can import `../crates/engine-wasm/pkg/*`.
- `server.headers` + `preview.headers`: COOP `same-origin`, COEP `require-corp`, CORP `same-origin`.
- `worker.format: 'es'`.
- `strictPort: true` to avoid silent port shifts.

## DOM / input
- Single hidden `<textarea id="input">` overlays canvas at `opacity: 0.01` (NOT `0` — Safari skips events on opacity:0), `pointer-events: auto`.
- `beforeinput`: `ts/src/input/input-types.ts` says what each `inputType` becomes.
- **A Ctrl shortcut asks `shortcutChord(e)` (`@nge/core` `keyChord.ts`), never `e.ctrlKey` alone (issue #678).** Windows delivers AltGr as Ctrl+Alt, so AltGr+Z (`ż`) undid instead of typing. `'ctrl'` = Ctrl / Cmd without Alt, `'ctrl-alt'` = a real Ctrl+Alt chord (never the same command as `'ctrl'`), `'none'` = everything else, AltGr characters included. WHICH key it is answers `shortcutCode(e)` (issue #971), never `e.code` or `e.key` compared with a letter: the Latin letter the press types (German Ctrl+Z is `code: 'KeyY'`), else the physical key (an Arabic layout types no Latin letter). The document's Ctrl shortcuts are the table in `ts/src/input/edit-shortcuts.ts`. e2e: `altgr-typing.spec.ts`.
- **F1 lists every key, from `packages/ui/src/keyList.ts` (issue #1187).** A new key needs its row there (one of `formatShortcuts.ts` its group and words: tsc asks for them), else a test fails: `ts/src/key-list.test.ts` compares the list with the handlers press by press, both ways, and `ts/e2e/key-list.spec.ts` presses every listed key and every F key in the page.
- Test mode (`?test=<case>`): hide chrome (`status.style.display = 'none'`).

## CSS conventions
- Canvas sized in main thread before `transferControlToOffscreen()`. Per-case dimensions in `canvasSizeForCase(testCase)`.
- A4 cases: 595 × 842 pt (canvas pixels = engine `A4Page::a4()` 1:1).

## Watch out for
- `cwd` drifts between bash sessions. Prefer absolute paths in scripts.
- `chrome --virtual-time-budget` does NOT wait for real I/O. Use `page.waitForFunction(() => window.__paintIdle)`.
- Filter `Failed to load resource` console errors (browser auto-fetches `/favicon.ico`).
- Worker `console.log` goes to `console`, not main-thread devtools tabs.
