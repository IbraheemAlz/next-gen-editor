/**
 * createCaretReveal — issue #387: keep the caret visible after keyboard
 * navigation and typing.
 *
 * Follows `createEditorState().caretRevealSeq` (the engine stamps
 * `SELECTION_CHANGED.reveal_caret` from the command's `bridge::meta`
 * classification: navigation, typing, edits, undo — never a pointer
 * gesture, Ctrl+A or a zoom) and scrolls the host's viewport minimally so
 * the caret stays inside it, with a margin. The mapping from the engine's
 * caret rect (absolute document device px) to the viewport's scroll
 * content is the host's — it owns the page layout and the zoom.
 *
 * Issue #486 — the reveal is a *consequence* of an earlier input and must
 * never undo a later scroll of the user's. So:
 *
 *  - when the host can place the caret at the moment the selection event
 *    arrives (`caretBox` answers), the scroll happens THERE, in the same
 *    task — there is no gap left for a user scroll to fall into. A second,
 *    cheap pass one frame later (with a timer fallback for a hidden tab)
 *    re-checks only when the layout settled late (a repaint that grew the
 *    document resized the host's DOM, or the first write was clamped);
 *  - when it cannot place the caret yet, that frame pass places it;
 *  - when it can only estimate the place (issue #845: a jump past the
 *    pages laid out so far is answered before their cards are mounted, and
 *    the estimate is off by the rounding of every card in between), the
 *    pass is repeated after each paint until the caret's page is there;
 *  - either way the reveal stands down if a user scroll intent arrived
 *    after the command was sent (`revealIntent.ts`): `wheel`, `touchmove`,
 *    a press on the scrollbar, a key pressed on the scroller itself, or a
 *    `scroll` event that is not the echo of the reveal's own write.
 *
 * Issue #1451 — text that an edit leaves selected (Undo after Ctrl+A and Bold, a
 * sort) is shown as a selection, not by its far end: a view that shows a part of
 * it stays (`caretReveal.ts` `selectionBox`).
 *
 * Issue #850 — "Go to page" is the one move that shows more than its caret:
 * the page is scrolled to from its TOP (`caretReveal.ts` `pageTopScroll`).
 * It lives here, not in a second scroller beside this one, so both obey the
 * same ledger of user scrolls. `createEditorCommands().goToPage` calls
 * `revealCaretPage(engine, sentAt)` once the engine moved the caret (also
 * when the caret already was there: the user may have scrolled away). A page
 * this very command laid out is not painted when its reply arrives, so the
 * request waits for the paint that brings its geometry.
 *
 * Issue #1112 — other paper (margins, size, orientation, columns) moves every
 * line, and the caret with its text. The facade asks `holdCaret(engine)` before
 * it sends such a command; when the caret was in view and the new pages take
 * it out of the window, it is put back at the same height in it, as a zoom does
 * (`createZoomAnchor.ts`). A page that still shows the caret stands still, and
 * a caret out of view stays out of view. The zoom
 * that "Fit width" asks for when the paper changes belongs to it
 * (`holdThroughZoom`).
 */
import { createEffect, on, onCleanup, onMount, untrack } from 'solid-js';
import { useEngine, type EngineHandle } from './EngineProvider';
import { createEditorState } from './createEditorState';
import {
    CARET_REVEAL_MARGIN_PX,
    keepBoxVisible,
    pageTopScroll,
    revealScroll,
    selectionBox,
    type ViewBox,
} from './caretReveal';
import {
    ScrollIntentLedger,
    decideSync,
    decideVerify,
    isScrollbarPress,
    type RevealRequest,
} from './revealIntent';
import type { Rect } from './types';
import { sameZoom } from './zoomAnchor';

export interface CaretRevealOptions {
    /** The scrolling element; `undefined` (not mounted yet) skips. */
    viewport: () => HTMLElement | undefined;
    /** The engine caret rect (document device px) as a box in the
     *  viewport's scroll-content CSS px — zoom applied; `undefined` when it
     *  cannot be placed yet. */
    caretBox: (caret: Rect, viewport: HTMLElement) => ViewBox | undefined;
    /** Breathing room in CSS px (default {@link CARET_REVEAL_MARGIN_PX}). */
    margin?: number;
    /** Gate (default: always on). */
    enabled?: () => boolean;
}

const now = (): number => performance.now();

/** Issue #850 — a page asked for that never paints (a trapped worker, a host
 *  without page geometry) leaves no scroll behind for a later paint. */
const PAGE_REQUEST_TTL_MS = 3000;

/** What a mounted {@link createCaretReveal} does for the facade. */
interface RevealHost {
    showPage: (sentAt: number) => void;
    hold: () => (() => void) | undefined;
    throughZoom: (scale: number) => (() => void) | undefined;
}
const hosts = new WeakMap<EngineHandle, RevealHost>();

/** Issue #850 — scroll the page that holds the caret into view from its top.
 *  Called by the facade's `goToPage` with the time its command was sent (a
 *  user scroll after that wins). A no-op for an engine no host mounted
 *  {@link createCaretReveal} for. Internal to `@nge/core`. */
export function revealCaretPage(engine: EngineHandle, sentAt: number): void {
    hosts.get(engine)?.showPage(sentAt);
}

/** Issue #1112 — asked by the facade before it sends a command that moves
 *  every line. The answer, called behind the engine's reply, keeps the caret
 *  in the window if the document changed (a user scroll after the command was
 *  sent wins); `undefined`: the caret is not in view.
 *  Internal to `@nge/core`. */
export function holdCaret(engine: EngineHandle): (() => void) | undefined {
    return hosts.get(engine)?.hold();
}

/** Issue #1112 — asked by the facade before it sends a zoom: is a caret held
 *  over a change of paper? Then it is held until this zoom has painted, and
 *  the zoom needs no anchor of its own. The answer is called when the engine
 *  has replied: it lays the pages out before that, however long they are.
 *  Internal to `@nge/core`. */
export function holdThroughZoom(engine: EngineHandle, scale: number): (() => void) | undefined {
    return hosts.get(engine)?.throughZoom(scale);
}

export function createCaretReveal(opts: CaretRevealOptions): void {
    const state = createEditorState();
    const engine = useEngine();
    const ledger = new ScrollIntentLedger();
    let frame: number | undefined;
    let fallback: ReturnType<typeof setTimeout> | undefined;
    /** The reveal waiting for its verification pass (the newest event wins:
     *  a burst of keystrokes is one pass per frame). */
    let pending: RevealRequest | undefined;
    /** Issue #850 — the page waiting to be shown from its top. */
    let page: (RevealRequest & { placed: boolean }) | undefined;
    /** Issue #1112 — the caret to put back `above` px below the window's top
     *  edge; not before the new pages are `painted`, and until `zoom` is there
     *  when one was asked for. */
    let held:
        | (RevealRequest & { above: number; painted: boolean; placed: boolean; zoom?: number })
        | undefined;
    /** The reveal that was placed by estimate, until its page is there. */
    let estimated: RevealRequest | undefined;

    /* ---- user scroll intent: listeners on the current viewport ---- */
    let watched: HTMLElement | undefined;
    let unwatch: (() => void) | undefined;
    const watch = (viewport: HTMLElement | undefined): void => {
        if (viewport === watched) return;
        unwatch?.();
        unwatch = undefined;
        watched = viewport;
        if (!viewport) return;
        const intent = (): void => ledger.noteIntent(now());
        const onScroll = (): void => {
            ledger.noteScroll(viewport.scrollTop, viewport.scrollLeft, now());
        };
        const onPointerDown = (e: PointerEvent): void => {
            if (e.target !== viewport) return;
            const r = viewport.getBoundingClientRect();
            if (
                isScrollbarPress({
                    clientX: e.clientX,
                    clientY: e.clientY,
                    rect: r,
                    clientLeft: viewport.clientLeft,
                    clientTop: viewport.clientTop,
                    clientWidth: viewport.clientWidth,
                    clientHeight: viewport.clientHeight,
                })
            ) {
                intent();
            }
        };
        /* Only a key pressed ON the scroller (Space / PageDown / arrows on a
           focused scroll container) scrolls it; keys typed into the hidden
           textarea bubble through here as a different target. */
        const onKeyDown = (e: KeyboardEvent): void => {
            if (e.target === viewport) intent();
        };
        const passive = { passive: true } as const;
        viewport.addEventListener('wheel', intent, passive);
        viewport.addEventListener('touchmove', intent, passive);
        viewport.addEventListener('pointerdown', onPointerDown, passive);
        viewport.addEventListener('keydown', onKeyDown, passive);
        viewport.addEventListener('scroll', onScroll, passive);
        unwatch = () => {
            viewport.removeEventListener('wheel', intent);
            viewport.removeEventListener('touchmove', intent);
            viewport.removeEventListener('pointerdown', onPointerDown);
            viewport.removeEventListener('keydown', onKeyDown);
            viewport.removeEventListener('scroll', onScroll);
        };
    };

    const cancelTimers = (): void => {
        if (frame !== undefined) cancelAnimationFrame(frame);
        if (fallback !== undefined) clearTimeout(fallback);
        frame = undefined;
        fallback = undefined;
    };

    /** Run `write`, marking what it did to the scroll offsets as the
     *  reveal's own so its `scroll` event is not mistaken for the user's. */
    const scrolling = (viewport: HTMLElement, write: () => void): void => {
        const beforeTop = viewport.scrollTop;
        const beforeLeft = viewport.scrollLeft;
        write();
        if (viewport.scrollTop !== beforeTop || viewport.scrollLeft !== beforeLeft) {
            ledger.noteOwnWrite(viewport.scrollTop, viewport.scrollLeft);
        }
    };

    const margin = (): number => opts.margin ?? CARET_REVEAL_MARGIN_PX;

    const boxFor = (viewport: HTMLElement): ViewBox | undefined => {
        const caret = untrack(state.caret);
        return caret ? opts.caretBox(caret, viewport) : undefined;
    };

    /** Where the selection begins if that is what to show, else the caret. */
    const goalFor = (viewport: HTMLElement): ViewBox | undefined => {
        const [first] = untrack(state.revealsSelection) ? untrack(state.rects) : [];
        return first ? opts.caretBox(first, viewport) : boxFor(viewport);
    };

    /** Scroll `goal` into view, and the lines of the selection it begins. */
    const apply = (viewport: HTMLElement, goal: ViewBox): void => {
        const end = untrack(state.revealsSelection) ? untrack(state.rects).at(-1) : undefined;
        const last = end && opts.caretBox(end, viewport);
        const box = last ? selectionBox(viewport, goal, last, margin()) : goal;
        if (box) scrolling(viewport, () => keepBoxVisible(viewport, box, margin()));
    };

    const enabled = (): boolean => !opts.enabled || untrack(opts.enabled);

    /** One frame from now (a timer where rAF is paused: a hidden tab), the
     *  verification pass; a burst shares one. */
    const schedule = (): void => {
        if (frame === undefined) frame = requestAnimationFrame(verify);
        if (fallback === undefined) fallback = setTimeout(verify, 120);
    };

    /** The viewport, for a request that waited for its paint and is not too
     *  late for it. */
    const viewportFor = (req: RevealRequest): HTMLElement | undefined => {
        const viewport = opts.viewport();
        watch(viewport);
        const late = now() - req.eventAt > PAGE_REQUEST_TTL_MS;
        return enabled() && !late ? viewport : undefined;
    };

    /** Issue #850 — show the requested page from its top, if it can be
     *  placed yet; a user scroll since the request ends it. */
    const placePage = (): void => {
        const req = page;
        if (!req) return;
        const viewport = viewportFor(req);
        if (!viewport || ledger.supersedes(req)) {
            page = undefined;
            return;
        }
        const caret = untrack(state.caret);
        const box = boxFor(viewport);
        const to =
            caret && box
                ? pageTopScroll(viewport, caret, box, untrack(state.pageGeometry), margin())
                : undefined;
        if (!to) return;
        scrolling(viewport, () => {
            viewport.scrollTop = to.top;
            viewport.scrollLeft = to.left;
        });
        req.placed = true;
    };

    /** Issue #1112 — put the held caret back at its height in the window, if
     *  its page is painted; a user scroll since the command ends it. */
    const placeHeld = (): void => {
        const req = held;
        if (!req?.painted) return;
        const viewport = viewportFor(req);
        const box = viewport && boxFor(viewport);
        /* The browser scrolls too when the pages change their size: that is
           no wish of the user's. */
        if (!viewport || !box || ledger.touchedSince(req.sentAt)) {
            held = undefined;
            return;
        }
        /* Its page card comes with a later paint. */
        if (box.estimated) return;
        if (revealScroll(viewport, box, 0)) {
            scrolling(viewport, () => {
                viewport.scrollTop = box.top - req.above;
                keepBoxVisible(viewport, box, 0);
            });
        }
        req.placed = true;
    };

    /* The frame / timer pass. */
    const verify = (): void => {
        const req = pending;
        cancelTimers();
        pending = undefined;
        /* Issue #1112 — the same for the caret held over a change of paper. */
        placeHeld();
        const zoom = held?.zoom;
        if (held?.placed && (zoom === undefined || sameZoom(zoom, untrack(state.zoom)))) {
            held = undefined;
        }
        /* Issue #850 — a page shown from its top is placed once more now that
           the page cards have settled, and is done: it shows the caret too,
           so the minimal reveal has nothing left to do. */
        placePage();
        if (page?.placed) {
            page = undefined;
            return;
        }
        if (!req || !enabled()) return;
        const viewport = opts.viewport();
        watch(viewport);
        if (!viewport) return;
        const box = goalFor(viewport);
        if (decideVerify(ledger, req, box !== undefined) === 'reveal' && box) {
            apply(viewport, box);
            if (box.estimated) estimated = req;
        }
    };

    const verifySoon = (req: RevealRequest): void => {
        pending = req;
        schedule();
    };

    createEffect(
        on(
            state.pageGeometry,
            () => {
                if (estimated === undefined || pending !== undefined) return;
                const req = estimated;
                estimated = undefined;
                verifySoon(req);
            },
            { defer: true },
        ),
    );

    createEffect(
        on(
            state.caretRevealSeq,
            () => {
                if (!enabled()) return;
                const eventAt = now();
                /* The newest selection-moving command the client sent: any
                   scroll the user made after it is their last word. A client
                   that does not say falls back to "the reply arrived". */
                const sentAt = Math.min(engine.lastSelectionMoveSentAt ?? eventAt, eventAt);
                const req: RevealRequest = { sentAt, eventAt };
                /* A newer caret move is where the user is now. */
                page = undefined;
                held = undefined;
                estimated = undefined;
                const viewport = opts.viewport();
                watch(viewport);
                if (!viewport) return;
                const box = goalFor(viewport);
                const verdict = decideSync(ledger, req, box !== undefined);
                if (verdict === 'superseded') {
                    pending = undefined;
                    cancelTimers();
                    return;
                }
                if (verdict === 'now' && box) apply(viewport, box);
                verifySoon(req);
            },
            { defer: true },
        ),
    );

    /* Issue #850 — the paint that brings the geometry of the page asked for
       (issue #1112: of the new paper). A microtask, because this event reaches
       the host's own `PAINTED` handler too, in either order: the page cards
       are up to date then. */
    createEffect(
        on(
            [state.paintVersion, state.pageGeometry],
            () => {
                if (!page && !held) return;
                if (held) held.painted = true;
                queueMicrotask(() => {
                    placePage();
                    placeHeld();
                });
                schedule();
            },
            { defer: true },
        ),
    );
    const showPage = (sentAt: number): void => {
        if (!enabled()) return;
        const eventAt = now();
        held = undefined;
        page = { sentAt: Math.min(sentAt, eventAt), eventAt, placed: false };
        placePage();
        schedule();
    };
    const hold = (): (() => void) | undefined => {
        const viewport = opts.viewport();
        watch(viewport);
        const box = viewport && enabled() ? boxFor(viewport) : undefined;
        if (!viewport || !box || revealScroll(viewport, box, 0)) return undefined;
        const sentAt = now();
        const above = box.top - viewport.scrollTop;
        const revision = untrack(state.documentRevision);
        return () => {
            /* The paper it had, or a refusal: no paint follows. */
            if (untrack(state.documentRevision) === revision) return;
            held = { sentAt, eventAt: now(), above, painted: false, placed: false };
        };
    };
    const throughZoom = (scale: number): (() => void) | undefined => {
        if (!held || !viewportFor(held) || ledger.touchedSince(held.sentAt)) return undefined;
        const zoomed = { ...held, eventAt: Infinity, painted: false, placed: false, zoom: scale };
        held = zoomed;
        return () => {
            zoomed.eventAt = now();
        };
    };
    const host: RevealHost = { showPage, hold, throughZoom };
    hosts.set(engine, host);
    /* A scroll made between the first command and its reply counts too. */
    onMount(() => watch(opts.viewport()));

    onCleanup(() => {
        if (hosts.get(engine) === host) hosts.delete(engine);
        cancelTimers();
        pending = undefined;
        page = undefined;
        held = undefined;
        estimated = undefined;
        unwatch?.();
        unwatch = undefined;
        watched = undefined;
    });
}
