/* Phase 4 §4 — top-level Solid application.
 *
 * Owns the EngineClient lifecycle: spawns the worker, seeds the first paint,
 * drives crash recovery, and mirrors the `window.__*` hooks the Phase 2
 * exit-gate e2e specs depend on - issue #340: only in dev / `?test=` /
 * `VITE_NGE_DEV_HOOKS=1` builds (`dev-hooks.ts`); live validation against
 * a built bundle needs that flag too. Document state lives in the engine (§9) —
 * App holds only UI signals. */
import { batch, createEffect, createSignal, For, onCleanup, onMount, Show, untrack } from 'solid-js';
import { EditorCanvas } from './components/EditorCanvas';
import { ExtraPageCanvas } from './components/ExtraPageCanvas';
import { CaretOverlay } from './components/CaretOverlay';
import { DropCaretOverlay } from './components/DropCaretOverlay';
import { PageSelectionOverlay } from './components/PageSelectionOverlay';
import { ImageHandlesOverlay } from './components/ImageHandlesOverlay';
import { StoryModeOverlay } from './components/StoryModeOverlay';
import { TableLinesOverlay } from './components/TableLinesOverlay';
import { HiddenInput } from './components/HiddenInput';
import { CaretReveal } from './components/CaretReveal';
import { ZoomAnchor } from './components/ZoomAnchor';
import {
    breakNames,
    ChangeBars,
    CommentHighlights,
    ContentControls,
    EquationFrame,
    FindHighlights,
    focusEditorInput,
    formattingMarksShown,
} from '@nge/ui';
import { SdkShelf } from './sdk-bridge';
import { AccessibilityTree } from './components/AccessibilityTree';
import { Announcements } from './components/Announcements';
import { declareEmojiFaces } from './emojiFaces';
import { EngineClient, type RecoveryCause } from './engine/engine-client';
import { onDocumentSwap } from './state/document-swap';
import {
    createEngineStore,
    SCREEN_DPI_SCALE,
    selectedObject,
    type EngineStore,
} from './state/engine-store';
import { createMountedPages, pagesShown } from './state/mounted-pages';
import { createPageInView } from './state/page-in-view';
import { createPictureDesk } from './state/picture-desk';
import { startTelemetry } from './state/telemetry';
import { attachUnloadGuard } from './state/unload-guard';
import {
    demoStartPage,
    devHooksEnabled,
    installDevHook,
    resolveTelemetryEndpoint,
} from './dev-hooks';
import {
    createFontRegistry,
    createTelemetryConfig,
    formatPainterFor,
    t,
    type FontRegistry,
} from '@nge/core';
import type { Command, Event } from './engine/types';
import { topPos } from './engine/types';
import './styles/editor.css';
import './styles/caret.css';
import './styles/a11y.css';

/** The page an engine starts with, and the layout config of every other one.
 *  `font_id`: the seed / fallback-root face (`cfg.font_id`,
 *  `FontRegistry.seedFace`) - script-neutral text and scripts the engine's
 *  font stack does not specialise fall to it. The seed's Arabic run takes its
 *  own script default (Amiri). */
function startPage(font_id: string): Extract<Command, { type: 'RENDER_PAGE' }> {
    const seed: Extract<Command, { type: 'RENDER_PAGE' }> = {
        type: 'RENDER_PAGE',
        /* The demo page of the test server (`demoStartPage`): mixed Arabic /
           English, so the pointer and selection overlays have BiDi text to
           hit-test against. */
        text: 'Hello world مرحبا بالعالم',
        font_id,
        /* Issue #552 — an LTR document, Word's default: the direction a
           paragraph with no `w:bidi` of its own (an empty paragraph, a new
           table cell, digits only) takes. RTL here laid every empty
           paragraph and cell out right to left. An opened document keeps
           what its own `w:bidi` / `w:docDefaults` say. */
        base_direction: 'LTR',
        /* MIRRORED in `RenderConfig::shell_default` (crates/engine-wasm,
           issue #498): the canvas-less engine every native harness uses
           (`Engine::new_headless`) lays out with exactly these values, and
           the Rust test `shell_default_is_the_ts_boot_config` reads this
           block - change both together. */
        px_size: 24,
        line_height: 36,
        align: 'START',
        /* Engine scale = `dpr × screen_dpi_scale`. The engine outputs
           print-perfect layout points (1 pt = 1/72 in) but CSS pixels are
           1/96 in — multiplying by `96/72 = 4/3` lifts the print page to
           its true screen size so an A4 sheet renders at 794 × 1123 CSS
           px (Google Docs / Word at 100% zoom), not the tiny 595 × 842
           CSS px the raw points would produce. Pointer hit-testing keeps
           working because `pointer.ts` converts CSS clicks to device px
           via the same `dpr`, and the canvas backing store ends up sized
           at `layout_pt × dpr × 4/3 = CSS px × dpr` — clicks land in the
           right coordinate space without any extra math. */
        device_pixel_ratio: window.devicePixelRatio * SCREEN_DPI_SCALE,
    };
    return seed;
}

/** Issue #906 — the layout config alone: whatever is open stays. */
function layoutConfig(font_id: string): Command {
    const { text: _demoLine, type: _type, ...layout } = startPage(font_id);
    return { type: 'SET_LAYOUT_CONFIG', ...layout };
}

/** Load the minimal default font set + seed a blank A4 page. Runs on boot
 *  AND crash recovery, so it must (re)establish fonts from scratch each
 *  time — `Command::Recover` wipes the engine's font map. Answers with the
 *  face it laid the pages out with; none when a recovery brought its own.
 *
 *  Issues #85 / #97 — a recovery that brought the layout config back
 *  (`RecoveryInfo.layoutRestored`) brought the document, selection and undo
 *  window with it, and re-seeding via `RENDER_PAGE` would wipe exactly what
 *  was just recovered. That path only re-asserts the live device scale
 *  (which repaints and re-broadcasts the selection).
 *
 *  Issue #906 — the start page is for an engine nothing was opened in. A
 *  document opened while the fonts were loading (a host that opens a file at
 *  once, a file dropped on the loading screen), or recovered from a session
 *  that got no further, stays: it only gets the layout config. */
async function setupEngine(client: EngineClient, fonts: FontRegistry): Promise<string | undefined> {
    /* Forget any resident-font flags (recovery wiped the engine's map),
       then push the manifest's minimal boot set — one Latin + one
       dual-script Arabic — and its substitute faces. Every other declared
       font lazy-loads (JIT) the first time it is picked in the toolbar.
       Issue #329 — the substitute faces (Carlito for Calibri, Noto Naskh
       Arabic for Simplified Arabic, …) load in parallel with the boot set:
       a document opened (or recovered) next lays out in metric-compatible
       faces from its first paint, and `FONT_LOADED` / `DOCUMENT_LOADED`
       report what they stand in for. */
    fonts.reset();
    await fonts.loadDefaults();
    /* Issue #1135 — one font is enough to read and write with; without any
       the engine paints nothing. */
    const face = fonts.seedFace();
    if (face === undefined) throw new Error('no font could be loaded');
    /* Issue #472 - declare which loaded face shapes each script's text that
       names no font (`fonts.json` `defaults_by_script`: Latin ->
       Liberation Sans, Arabic -> Amiri). Without it the engine picks the
       first covering face BY ID, and the dual-script Amiri (`amiri` <
       `liberation`) won Latin text. Recovery wipes the engine's font setup
       along with its font map, so this runs on every (re)boot. */
    await fonts.applyScriptDefaults();
    /* Issue #1261 — the browser keeps the switch, no engine does. */
    if (formattingMarksShown()) {
        await client.dispatch({
            type: 'SET_FORMATTING_MARKS',
            enabled: true,
            names: breakNames(),
        });
    }
    if (client.lastRecovery?.layoutRestored) {
        const repaint = await client.dispatch({
            type: 'SET_DEVICE_SCALE',
            scale: window.devicePixelRatio * SCREEN_DPI_SCALE,
        });
        if (repaint.type !== 'ERROR') return undefined;
        /* Issue #1135 — the face it was laid out with did not come: it is laid
           out with one that did. */
        console.warn('[recovery] post-restore repaint:', repaint.message);
        const again = await client.dispatch(layoutConfig(face));
        if (again.type === 'ERROR') console.error('[recovery] no repaint:', again.message);
        return face;
    }
    /* Issue #906 — read in the task that dispatches the paint, once nothing
       that replaces the document is still in flight: an open dispatched
       later is handled after it. */
    while (client.openingDocument) await client.openingDocument;
    const paint = layoutConfig(face);
    const start: Command[] = client.holdsDocument
        ? [paint]
        : [
              /* Issue #932 — the program starts on what File > New gives: an
                 empty page in Word's look. The layout config is what the
                 pages are painted with (the look is the document's own). */
              ...(demoStartPage() ? [startPage(face)] : [{ type: 'CLOSE_DOCUMENT' } as const, paint]),
              /* A collapsed caret at the document start, so the hidden input
                 has a position to insert at before the first pointer click. */
              {
                  type: 'SET_SELECTION',
                  range: { start: topPos(0, 0), end: topPos(0, 0) },
                  caret: topPos(0, 0),
              },
          ];
    const replies = await Promise.all(start.map((cmd) => client.dispatch(cmd)));
    const failed = replies.find((evt) => evt.type === 'ERROR');
    /* Issue #54 — the boot paint's result event was previously
       discarded unchecked, so a failed first frame (`vello paint: …`)
       left a blank canvas with zero console evidence. */
    if (failed?.type === 'ERROR') {
        console.error('[boot] first paint failed:', failed.message);
    }
    return face;
}

/** D2.5: poll EngineStats every 5 s into `window.__lastStats` - a dev /
 *  live-validation hook, so it is started only under the dev-hooks flag
 *  (`devHooksEnabled()`, issue #389). The visible readout lives in the
 *  Dev HUD (`@nge/ui`, Ctrl+Shift+D), not in a fixed `#stats` box on every
 *  page. */
function startStatsPolling(client: EngineClient): void {
    if (!devHooksEnabled()) return;
    const poll = async (): Promise<void> => {
        try {
            const evt = await client.dispatch({ type: 'REQUEST_STATS' });
            if (evt.type !== 'STATS') return;
            installDevHook('__lastStats', evt);
        } catch (e: unknown) {
            console.warn('[stats] poll failed', e);
        }
    };

    void poll();
    setInterval(() => void poll(), 5000);
}

/** Issue #48 — transient visible banner for UI-side failures (e.g. a
 *  blocked clipboard write) that never reach the engine's `Event::Error`
 *  path. Auto-dismisses after 6 s (the FileMenu error-banner pattern);
 *  a newer error resets the timer. The matching assertive screen-reader
 *  announcement is piped by `store.setUiError` itself. */
function UiErrorBanner(props: { store: EngineStore }) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    createEffect(() => {
        const msg = props.store.uiError();
        if (timer !== undefined) clearTimeout(timer);
        if (msg !== null) {
            timer = setTimeout(() => props.store.setUiError(null), 6000);
        }
    });
    onCleanup(() => {
        if (timer !== undefined) clearTimeout(timer);
    });
    return (
        <Show when={props.store.uiError()}>
            <div class="ui-error-banner" role="alert" dir="auto">
                {t(props.store.uiError() ?? '')}
            </div>
        </Show>
    );
}

/** Issue #1386 - how long what was typed behind a click waits for the fonts of its
 *  page, and with it the keys pressed since. */
const FONTS_MS = 5_000;
/** Issue #1135 - when the loading screen says that it takes long. */
const SLOW_START_MS = 20_000;
/** More than the three traps that switch the renderer (`VELLO_TRAP_LIMIT`). */
const DEATHS_IN_A_ROW = 5;

export function App() {
    /* Canvas generation — bumped on every crash so Solid remounts a fresh
       <canvas>; a consumed OffscreenCanvas cannot be re-transferred. */
    const [canvasGen, setCanvasGen] = createSignal(0);
    const [booting, setBooting] = createSignal(true);
    /* Issues #1098 / #1135 - the loading screen says so when there is nothing
       to wait for any more, and offers to try again: `again`. A start that
       takes long may be waiting for a server that never answers. */
    const [failure, setFailure] = createSignal<{ again: () => void }>();
    const [slow, setSlow] = createSignal(false);
    createEffect(() => {
        canvasGen();
        setSlow(false);
        if (!booting() || failure()) return;
        const timer = setTimeout(() => setSlow(true), SLOW_START_MS);
        onCleanup(() => clearTimeout(timer));
    });
    /* Until the engine has once been up, the log on disk is the last
       session's, which a new page sets aside and offers (issue #388). */
    const startAgain = (): void => {
        if (!client.restartable) {
            window.location.reload();
            return;
        }
        setFailure(undefined);
        focusEditorInput();
        void client.restartInPlace();
    };
    /* Traps with no start that got through between them. */
    let diedStarting = 0;
    const onStartFailed = (generation: number, error: unknown): void => {
        /* A crash ended that start: the next one is under way, or the crash
           overlay has the word. */
        if (generation !== canvasGen() || diedStarting > DEATHS_IN_A_ROW) return;
        console.error('[boot] the engine did not start:', error);
        if (booting()) setFailure({ again: startAgain });
    };
    let firstReady = true;
    const [anotherDocument, setAnotherDocument] = createSignal(false);
    let viewportEl: HTMLDivElement | undefined;

    /* Issue #98 — a crash can take the box of an answer to a comment along: when
       the change that was lost is the comment. The rest of the answer is not for
       the document: it went over the text the comment is about, which is still
       selected. So a key that is nobody's (#1155) waits until something has the
       focus again. */
    let answering = false;
    /* Somebody's effect may be what moves the focus: `booting` is not its. */
    const onFocusIn = (): void => {
        if (!untrack(booting)) answering = false;
    };
    document.addEventListener('focusin', onFocusIn);
    onCleanup(() => document.removeEventListener('focusin', onFocusIn));

    /* EngineClient.onTrap calls this after rejecting in-flight requests.
       Bumping the generation remounts EditorCanvas → fresh canvas → recover(). */
    const onCrash = (cause: RecoveryCause): void => {
        if (cause !== 'trap') diedStarting = 0;
        else diedStarting = booting() ? diedStarting + 1 : 1;
        answering ||=
            document.activeElement?.matches('textarea:not([data-nge-hidden-input])') ?? false;
        /* Issue #98 — in one step: a shell that is `inert` for a moment has
           lost the focus of whoever is typing. */
        batch(() => {
            setFailure(undefined);
            setBooting(true);
            setAnotherDocument(cause === 'session-restore');
            /* Issue #1135 - an engine that dies in every start is not started for
               ever: the crash overlay says what can be done. */
            if (diedStarting <= DEATHS_IN_A_ROW) setCanvasGen((g) => g + 1);
        });
    };
    /* A start that failed has the keyboard: "Try again". */
    const restarting = (): boolean => booting() && canvasGen() > 0 && !failure();

    const client = new EngineClient('interactive', onCrash);
    const dispatch = (cmd: Command): Promise<Event> => client.dispatch(cmd);
    /* Issue #340 - dev hooks: dev server / `?test=` / VITE_NGE_DEV_HOOKS=1
       builds only (see `dev-hooks.ts`). Live validation and Playwright
       need the flag in any non-dev build; a release build has none of
       these handles on `window`. */
    installDevHook('__engineClient', client);
    installDevHook('__dispatch', dispatch);
    installDevHook('__forceContextLoss', (pageIndex, phase) =>
        client.forceContextLoss(pageIndex, phase),
    );

    /* Issue #51 — the engine restarts its lazy-layout band at the top on
       a document swap; mirror it DOM-side, or the first SET_VIEWPORT
       after open would re-bump the band straight back to the OLD
       document's scroll depth and lay all of that out again. (Issue #399 —
       File > New / Close swap it too.) */
    onCleanup(
        onDocumentSwap(client, () => {
            if (viewportEl) viewportEl.scrollTop = 0;
        }),
    );

    /* Data-driven font registry — single instance shared by the boot
       sequence (loadDefaults) and the toolbar (JIT ensureFont) so a font
       loaded by either path is cached once. Manifest: public/fonts.json. */
    const fontRegistry = createFontRegistry(client);
    installDevHook('__fontRegistry', fontRegistry);
    createEffect(() => {
        if (fontRegistry.manifestReady()) void fontRegistry.loadManifest().then(declareEmojiFaces);
    });

    /* Issue #86 — D5.7 telemetry opt-in flag, shared with `SettingsMenu`
       (via `TelemetryProvider`, wired in `SdkShelf`) and the collector
       started in `onReady` below. Issue #340 - the endpoint comes from the
       build constant `VITE_NGE_TELEMETRY_ENDPOINT` (or a host-supplied
       `EngineProvider` prop); the `?telemetryEndpoint=` URL parameter is
       an e2e / local-debug hook honoured only under the dev-hooks flag. */
    const telemetryConfig = createTelemetryConfig();
    const telemetryEndpoint = resolveTelemetryEndpoint();
    installDevHook('__setTelemetryEnabled', telemetryConfig.setEnabled);

    /* §9 store — mirrors engine SELECTION_CHANGED events into signals the
       caret + selection overlays render from. */
    const store = createEngineStore(client);
    /* Issue #853 — first of all listeners on `window`: see there. */
    const crop = createPictureDesk(store, client);

    /* Issue #850 — the status bar's page counter follows the view. */
    const pageInView = createPageInView(store, () => viewportEl);
    /* Issue #922 — a canvas and overlays only for the pages around the view. */
    const pageMounted = createMountedPages(store, () => viewportEl);

    /* Issue #254 — the comments rail selected a comment's text: bring the
       caret into view. The caret overlay is mounted on the page holding
       it; before the next frame it may still be moving. */
    const revealCaret = (): void => {
        requestAnimationFrame(() => {
            const caretEl = viewportEl?.querySelector<HTMLElement>('.caret');
            if (caretEl) {
                caretEl.scrollIntoView({ block: 'center', inline: 'nearest' });
                return;
            }
            const c = store.caret();
            if (viewportEl && c) {
                viewportEl.scrollTop = Math.max(0, c.y - viewportEl.clientHeight / 2);
            }
        });
    };

    /* Issue #388 - a reload / tab close with unsaved edits raises the
       browser's prompt (off via VITE_NGE_UNLOAD_GUARD=0 for hosts that
       autosave); the next boot offers the session back regardless. */
    onMount(() => onCleanup(attachUnloadGuard(client)));

    /* Engine scale follows monitor / browser-zoom DPR changes. A
       `matchMedia('(resolution: …dppx)')` query fires exactly once when
       the DPR leaves the queried value, so the listener re-chains onto a
       fresh query after every change. `SET_DEVICE_SCALE` swaps the boot
       device scale while preserving the user zoom (`SET_ZOOM` owns that
       factor) and repaints WITHOUT resetting the document
       (re-dispatching `RENDER_PAGE` would wipe user content). Skipped
       while booting — recovery's `setupEngine` re-seeds the live DPR. */
    onMount(() => {
        let mq: MediaQueryList | undefined;
        const onDprChange = (): void => {
            rearm();
            if (!booting()) {
                void client.dispatch({
                    type: 'SET_DEVICE_SCALE',
                    scale: window.devicePixelRatio * SCREEN_DPI_SCALE,
                });
            }
        };
        const rearm = (): void => {
            mq?.removeEventListener('change', onDprChange);
            mq = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
            mq.addEventListener('change', onDprChange);
        };
        rearm();
        onCleanup(() => mq?.removeEventListener('change', onDprChange));
    });

    /* Issue #1390 — nor does the browser say what it lost while nobody looked:
       whoever comes back to the tab gets the pages painted. Those in view at
       once, the others one by one, for a key pressed now is not to wait. */
    const repaintAll = async (): Promise<void> => {
        const shown = pagesShown(store, () => viewportEl);
        await client.repaintPages(shown);
        const pages = store.pageGeometry()?.tops.length ?? 0;
        for (let idx = 0; idx < pages; idx++) {
            const inView = idx >= shown.first && idx <= shown.last;
            if (!inView && pageMounted(idx)) await client.repaintPages({ first: idx, last: idx });
        }
    };
    onMount(() => {
        const onLookedAt = (): void => {
            if (document.visibilityState !== 'visible' || booting()) return;
            /* A worker that dies meanwhile has a successor with new canvases. */
            void repaintAll().catch(() => undefined);
        };
        document.addEventListener('visibilitychange', onLookedAt);
        onCleanup(() => document.removeEventListener('visibilitychange', onLookedAt));
    });

    /* Issue #1135 - a start in another font than the one meant for it changes
       to that one when it comes. */
    let laidOutWith: string | undefined;
    createEffect(() => {
        const face = fontRegistry.seedFace();
        if (booting() || face === undefined || face === laidOutWith) return;
        laidOutWith = face;
        void dispatch(layoutConfig(face)).catch(() => undefined);
    });

    /* Runs once EditorCanvas has handed the engine its surface (init/recover).
       `false`: a crash has begun another generation meanwhile. */
    const onReady = async (generation: number, initMs: number): Promise<boolean> => {
        if (generation === 0) {
            window.__bootMs = initMs;
            window.__engineReady = true;
        }
        /* Issue #66 — every generation, not just boot: a respawned worker
           re-probes the GPU and may land on a different backend than the
           one that trapped. `client.renderer` is the recovered engine's
           own report after `recover()`. */
        window.__renderer = client.renderer;
        /* Issue #906 — a crash while the fonts were loading started the next
           generation, which finishes the boot. */
        let newFace: string | undefined;
        for (let ready = false; !ready; ) {
            try {
                newFace = await setupEngine(client, fontRegistry);
                laidOutWith = newFace ?? laidOutWith ?? fontRegistry.seedFace();
                ready = true;
            } catch (e: unknown) {
                if (generation !== canvasGen()) return false;
                /* Issue #1135 — the engine is up: only the fonts are asked for
                   again. */
                console.error('[boot] the start stopped:', e);
                await new Promise<void>((again) => setFailure({ again }));
                setFailure(undefined);
            }
            if (generation !== canvasGen()) return false;
        }
        /* Issue #1386 — a click finds its place in the lines it was made in: the pages
           need the fonts they had. The keys that wait come behind it. */
        if (client.waitsForPages) {
            const there = await Promise.race([
                fontRegistry
                    .settled()
                    .then(() => newFace === undefined && fontRegistry.awaited().length === 0),
                new Promise<false>((tooLate) => setTimeout(tooLate, FONTS_MS, false)),
            ]);
            if (generation !== canvasGen()) return false;
            await client.pagesStand(there ? window.devicePixelRatio * SCREEN_DPI_SCALE : undefined);
            if (generation !== canvasGen()) return false;
        }
        client.keysGo();
        setBooting(false);
        /* The hidden input could not take the focus while the shell was
           inert behind the loading screen. */
        const nowhere = !document.activeElement || document.activeElement === document.body;
        answering &&= nowhere;
        if (nowhere && !answering) focusEditorInput();
        /* Issue #54 — the boot paint presents while the opaque
           `.boot-overlay` still covers the canvas, and WebGPU may
           legitimately drop an occluded frame (wgpu documents
           Occluded/Timeout as "skip and try again"); nothing else
           repainted until the first mutation. Present one settle frame
           AFTER the overlay is gone, so `__paintIdle` means "a frame
           was presented unoccluded" on both renderers. Issue #1390 —
           it is painted though nothing changed since. */
        /* Timeout-raced: Chrome throttles rAF in hidden tabs, and boot
           must not stall until the tab is foregrounded. */
        await new Promise<void>((r) => {
            const fallback = setTimeout(r, 250);
            requestAnimationFrame(() => {
                clearTimeout(fallback);
                r();
            });
        });
        const settle = await client
            .repaintPages(pagesShown(store, () => viewportEl))
            .catch((e: unknown) => ({ type: 'ERROR' as const, message: String(e) }));
        if (generation !== canvasGen()) return false;
        if (settle.type === 'ERROR') {
            console.error('[boot] settle repaint failed:', settle.message);
        }
        /* Issue #1179 — and the pictures on it are decoded. */
        const idle = () => {
            window.__paintIdle = true;
        };
        client.picturesPainted().then(idle, idle);
        /* Issue #330 — generation 0 can also be a recovery (a carried-over reload). */
        if (generation > 0 || client.lastRecovery !== undefined) {
            window.__recovered = true;
        }
        if (firstReady) {
            firstReady = false;
            startStatsPolling(client);
            /* Issue #86 — D5.7 real telemetry transport. Opt-in only
               (`telemetryConfig.enabled`, off by default, toggled from
               Settings); with no endpoint configured, an
               opted-in session still only logs to the console (dev-safe —
               see `ConsoleTransport`), never fires a real network request. */
            startTelemetry(client, {
                enabled: telemetryConfig.enabled,
                endpoint: telemetryEndpoint,
            });
        }
        return true;
    };

    return (
        <>
            {/* SDK shelf — every UI surface ships through `@nge/ui`
                wired through `@nge/core`. The legacy Phase-4
                `Toolbar` + `TablePanel` were retired in the post-
                `v0.6.0-beta.2` purge (1109 LOC removed). The editor
                canvas mounts inside the shell's main grid track via
                the children slot; `engineReady` gates the right-rail
                snapshot calls so they don't fire before INIT. */}
            <SdkShelf
                client={client}
                fontRegistry={fontRegistry}
                telemetry={telemetryConfig}
                telemetryEndpoint={telemetryEndpoint}
                engineReady={() => !booting()}
                engineRestarting={restarting}
                anotherDocument={anotherDocument}
                startFailed={() => failure() !== undefined}
                onRevealCaret={revealCaret}
                selectedObject={selectedObject}
                pageInView={pageInView}
            >
                <div
                    class="editor-viewport"
                    classList={{
                        'editor-viewport--painting': formatPainterFor(client).mode() !== 'off',
                    }}
                    ref={viewportEl}
                >
                    {/* Issue #387 — keyboard-driven caret moves scroll the
                        caret into view (pointer clicks never do). */}
                    <CaretReveal store={store} viewport={() => viewportEl} />
                    {/* Issue #312 - a zoom keeps the caret (or the viewport centre) in place. */}
                    <ZoomAnchor store={store} viewport={() => viewportEl} />
                    {/* Phase 6c multi-canvas DOM — one `.editor-page` per
                        paginated page. Page 0 hosts the boot canvas (the
                        engine's INIT surface + selection / caret overlays
                        anchor here). Pages 1+ are independent
                        `ExtraPageCanvas` elements that transfer a fresh
                        OffscreenCanvas to the worker via
                        `engine.set_page_canvas`. DevTools sees each
                        page as its own DOM node — no more single 30 k-px
                        canvas hitting Safari's 4 k limit. */}
                    {/* Issue #51 — virtual scroll range. Mounted pages
                        cover only the laid-out band; the min-height
                        spacer from the engine's running estimate lets
                        the user scroll INTO the unlaid tail, which is
                        what triggers the scroll-driven EXPAND_LAYOUT.
                        The estimate converges to the real height as
                        layout fills in (it can adjust in either
                        direction — AVG_BLOCK_HEIGHT_PT is a fudge).
                        Device px → CSS px via dpr. */}
                    {/* Issue #280 — every page card is sized from the
                        engine's reported page geometry (device px ÷ the
                        device-px-per-CSS-px ratio), and the inter-page gap
                        from the engine zoom, so a zoom visibly resizes the
                        pages and the scroll range grows with them. */}
                    <div
                        class="editor-pages"
                        style={{
                            'min-height': `${store.deviceToCss(
                                Math.max(
                                    store.estimatedDocumentHeight(),
                                    store.documentHeight(),
                                ),
                            )}px`,
                            gap: `${store.pageGapCss()}px`,
                        }}
                    >
                        <div
                            class="editor-page"
                            data-page-index="0"
                            style={{
                                width: `${store.pageCardCss(0).w}px`,
                                height: `${store.pageCardCss(0).h}px`,
                            }}
                        >
                            <For each={[canvasGen()]}>
                                {(generation) => (
                                    <EditorCanvas
                                        client={client}
                                        store={store}
                                        generation={generation}
                                        onReady={onReady}
                                        onStartFailed={onStartFailed}
                                    />
                                )}
                            </For>
                            {/* Issue #387 — commented text, tinted. */}
                            <CommentHighlights pageIdx={0} />
                            <FindHighlights pageIdx={0} />
                            <ChangeBars pageIdx={0} />
                            {/* Issue #862 — the control the caret is in. */}
                            <ContentControls pageIdx={0} />
                            <EquationFrame pageIdx={0} />
                            <PageSelectionOverlay store={store} pageIdx={0} />
                            <CaretOverlay store={store} pageIdx={0} />
                            <DropCaretOverlay store={store} pageIdx={0} />
                            <ImageHandlesOverlay
                                store={store}
                                client={client}
                                crop={crop}
                                pageIdx={0}
                            />
                            <StoryModeOverlay store={store} pageIdx={0} />
                            <TableLinesOverlay pageIdx={0} />
                            <HiddenInput
                                client={client}
                                store={store}
                                engineReady={!booting()}
                                takesStrayKeys={() => !answering}
                            />
                        </div>
                        {/* Extra pages live under a `booting` boundary: a
                            crash flips `booting` true, disposing them; the
                            completed recovery flips it back, remounting
                            fresh <canvas> elements whose surfaces
                            re-register with the RESPAWNED worker. The old
                            surfaces died with the trapped worker, and a
                            consumed OffscreenCanvas cannot be
                            re-transferred — plus `registerPageCanvas` must
                            not race the async `recover()` respawn. */}
                        <Show when={!booting()}>
                            <For each={Array.from({ length: Math.max(0, store.pageCount() - 1) }, (_, i) => i + 1)}>
                                {(idx) => (
                                    <ExtraPageCanvas
                                        client={client}
                                        store={store}
                                        crop={crop}
                                        pageIdx={idx}
                                        mounted={pageMounted(idx)}
                                    />
                                )}
                            </For>
                        </Show>
                    </div>
                </div>
            </SdkShelf>
            <AccessibilityTree client={client} />
            <Announcements store={store} />
            <UiErrorBanner store={store} />
            <Show when={booting() && !failure()}>
                <div class="boot-overlay" role="status" dir="auto">
                    <p>
                        {t(
                            restarting()
                                ? 'Restoring your document… You can go on typing.'
                                : 'Loading editor…',
                        )}
                    </p>
                    <Show when={slow()}>
                        <p>{t('This is taking longer than usual. Check your internet connection.')}</p>
                        <button type="button" onClick={startAgain}>
                            {t('Try again')}
                        </button>
                    </Show>
                </div>
            </Show>
            <Show when={failure()}>
                {(failed) => (
                    <div class="boot-overlay boot-overlay--failed" role="alert" dir="auto">
                        <p>{t('The editor could not be loaded. Check your internet connection and try again.')}</p>
                        <p>
                            {t(
                                client.holdsDocument
                                    ? 'Your document is kept.'
                                    : 'Text you had not saved is kept and will be offered to you.',
                            )}
                        </p>
                        <button
                            type="button"
                            ref={(el) => queueMicrotask(() => el.focus())}
                            onClick={() => failed().again()}
                        >
                            {t('Try again')}
                        </button>
                    </div>
                )}
            </Show>
        </>
    );
}
