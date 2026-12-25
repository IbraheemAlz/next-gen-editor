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
 * Issue #1092 — a jump to a place in the document (a link to a bookmark, a
 * heading, a cross-reference: `goToPlace`) puts the line it goes to near the
 * top of the view (`placeTopScroll`), on the same way: its text stands below
 * it and not under the edge. A comment is shown by its rail.
 *
 * And the keys that turn pages (`moveCaret`): Page Down and Page Up take the
 * window along, so that the caret keeps its height in it and one reads on
 * where one stopped; Ctrl+Home shows the document from its upper edge.
 *
 * Issue #1112 — other paper (margins, size, orientation, columns) moves every
 * line, and the caret with its text. The facade asks `holdCaret(engine)` before
 * it sends such a command; when the caret was in view and the new pages take
 * it out of the window, it is put back at the same height in it, as a zoom does
 * (`createZoomAnchor.ts`). A page that still shows the caret stands still, and
 * a caret out of view stays out of view. The zoom
 * that "Fit width" asks for when the paper changes belongs to it
 * (`holdThroughZoom`).
 *
 * Issue #1494 — a notice above the text takes its room from the viewport, and
 * gives it back: the text stays where it is on the screen (`steady`).
 */
import { createEffect, on, onCleanup, onMount, untrack } from 'solid-js';
import { useEngine, type EngineHandle } from './EngineProvider';
import { createEditorState } from './createEditorState';
import {
    CARET_REVEAL_MARGIN_PX,
    keepBoxVisible,
    pageTopScroll,
    placeTopScroll,
    revealScroll,
    selectionBox,
    windowAt,
    type ViewBox,
} from './caretReveal';
import {
    ScrollIntentLedger,
    decideSync,
    decideVerify,
    isScrollbarPress,
    type RevealRequest,
} from './revealIntent';
import type { DocumentPlace, Event, MoveDirection, Rect } from './types';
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

/** What a jump shows: the page the caret is on from its top (issue #850), the
 *  caret's line near the top of the view (issue #1092), or the window that
 *  begins `from` CSS px down the scroll content. */
type Jump = 'page' | 'place' | { from: number };

/** Where a key that turns pages takes the window: on or back by its height, or
 *  to the upper edge of the document. */
type Way = 'on' | 'back' | 'top';
const WAYS: Partial<Record<MoveDirection, Way>> = {
    PageDown: 'on',
    PageUp: 'back',
    DocHome: 'top',
};

/** What a mounted {@link createCaretReveal} does for the facade. */
interface RevealHost {
    show: (what: Jump, sentAt: number) => void;
    /** `send` a key that turns pages, and take the window along. */
    turn: (way: Way, send: () => Promise<Event>) => Promise<Event>;
    hold: () => (() => void) | undefined;
    throughZoom: (scale: number) => (() => void) | undefined;
}
const hosts = new WeakMap<EngineHandle, RevealHost>();

/** Issue #850 — scroll the page that holds the caret into view from its top.
 *  Called by the facade's `goToPage` with the time its command was sent (a
 *  user scroll after that wins). A no-op for an engine no host mounted
 *  {@link createCaretReveal} for. Internal to `@nge/core`. */
export function revealCaretPage(engine: EngineHandle, sentAt: number): void {
    hosts.get(engine)?.show('page', sentAt);
}

/** Issue #1092 — take the caret to a place in the document and show it near
 *  the top of the view. The one way there: `createEditorCommands().goToPlace`
 *  for a component, this for a host that follows a link where there is no
 *  component (Ctrl+click on the page). */
export async function goToPlace(
    engine: EngineHandle,
    place: DocumentPlace,
    select = false,
): Promise<Event> {
    const sentAt = now();
    const evt = await engine.dispatch({ type: 'GO_TO_PLACE', place, select });
    if (evt.type !== 'ERROR' && place.type !== 'COMMENT') {
        hosts.get(engine)?.show('place', sentAt);
    }
    return evt;
}

/** Move the caret by a key. Page Down and Page Up take the window along by the
 *  step the caret makes, Ctrl+Home goes to the upper edge of the document; the
 *  view follows every other move only as far as it takes to see the caret.
 *  `createEditorCommands().moveCaret` for a component, this for a host whose
 *  keys come in where there is none. */
export async function moveCaret(
    engine: EngineHandle,
    direction: MoveDirection,
    extend = false,
): Promise<Event> {
    const send = (): Promise<Event> => engine.dispatch({ type: 'MOVE_CARET', direction, extend });
    const way = WAYS[direction];
    const host = hosts.get(engine);
    return way && host ? host.turn(way, send) : send();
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
    /** Issues #850 / #1092 — the jump whose target waits to be shown. */
    let jump: (RevealRequest & { what: Jump; placed: boolean }) | undefined;
    /** Issue #1112 — the caret to put back `above` px below the window's top
     *  edge; not before the new pages are `painted`, and until `zoom` is there
     *  when one was asked for. */
    let held:
        | (RevealRequest & { above: number; painted: boolean; placed: boolean; zoom?: number })
        | undefined;
    /** The reveal that was placed by estimate, until its page is there. */
    let estimated: RevealRequest | undefined;
    /** The last key that turned pages and the window it leads to. The next one
     *  goes on from there, also when it is not answered yet, or the view stands
     *  off it (`at`), to show the caret or until there is room; not when something
     *  scrolled since, or moved the selection (`move`: when the last such command
     *  was sent). */
    let turned:
        | (RevealRequest & { what: { from: number }; at?: number; move: number | undefined })
        | undefined;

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
        const release = steady(viewport);
        unwatch = () => {
            release?.();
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

    /** Issue #1494 — what comes in or goes above `viewport` leaves its text in
     *  place, before the next frame is drawn: a click that is on its way finds
     *  the word it was meant for. At its very top the document moves along,
     *  instead of beginning under the notice. */
    const steady = (viewport: HTMLElement): (() => void) | undefined => {
        if (typeof ResizeObserver === 'undefined') return undefined;
        let edge = viewport.getBoundingClientRect().top;
        const size = new ResizeObserver(() => {
            const moved = viewport.getBoundingClientRect().top - edge;
            edge += moved;
            if (moved === 0 || viewport.scrollTop === 0 || !enabled()) return;
            scrolling(viewport, () => {
                viewport.scrollTop += moved;
            });
        });
        size.observe(viewport);
        return () => size.disconnect();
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

    /** Show the target of the jump, if it can be placed yet; a user scroll
     *  since the request ends it. */
    const placeJump = (): void => {
        const req = jump;
        if (!req) return;
        const viewport = viewportFor(req);
        if (!viewport || ledger.supersedes(req)) {
            jump = undefined;
            return;
        }
        const caret = untrack(state.caret);
        const box = boxFor(viewport);
        if (!caret || !box) return;
        const to =
            req.what === 'page'
                ? pageTopScroll(viewport, caret, box, untrack(state.pageGeometry), margin())
                : req.what === 'place'
                  ? placeTopScroll(viewport, box, margin())
                  : windowAt(viewport, req.what.from, box, margin());
        if (!to) return;
        scrolling(viewport, () => {
            viewport.scrollTop = to.top;
            viewport.scrollLeft = to.left;
        });
        /* About there: its page card comes with a later paint, and so does the
           room below in a document that is not laid out to its end. */
        const short =
            typeof req.what === 'object' &&
            viewport.scrollTop < req.what.from - 1 &&
            untrack(state.pageCount)?.complete === false;
        req.placed = !box.estimated && !short;
        if (turned && req.what === turned.what) turned.at = viewport.scrollTop;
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
        /* A jump is placed once more now that the page cards have settled, and
           is done: it shows the caret too, so the minimal reveal has nothing
           left to do. */
        placeJump();
        if (jump?.placed) {
            jump = undefined;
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
                jump = undefined;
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

    /* The paint that brings the geometry of the page jumped to (issue #1112:
       of the new paper). A microtask, because this event reaches the host's
       own `PAINTED` handler too, in either order: the page cards are up to
       date then. */
    createEffect(
        on(
            [state.paintVersion, state.pageGeometry],
            () => {
                if (!jump && !held) return;
                if (held) held.painted = true;
                queueMicrotask(() => {
                    placeJump();
                    placeHeld();
                });
                schedule();
            },
            { defer: true },
        ),
    );
    const show = (what: Jump, sentAt: number): void => {
        if (!enabled()) return;
        const eventAt = now();
        held = undefined;
        jump = { what, sentAt: Math.min(sentAt, eventAt), eventAt, placed: false };
        placeJump();
        schedule();
    };
    const turn = async (way: Way, send: () => Promise<Event>): Promise<Event> => {
        const viewport = opts.viewport();
        watch(viewport);
        if (!viewport || !enabled()) return send();
        const last = turned;
        const goesOn =
            last !== undefined &&
            last.move === engine.lastSelectionMoveSentAt &&
            !ledger.supersedes(last) &&
            Math.abs((last.at ?? viewport.scrollTop) - viewport.scrollTop) <= 1;
        const end = untrack(state.pageCount)?.complete
            ? viewport.scrollHeight - viewport.clientHeight
            : Infinity;
        const there = goesOn ? Math.min(last.what.from, end) : viewport.scrollTop;
        /* The step of the engine: the height of the window. */
        const step = viewport.clientHeight;
        const from = { on: there + step, back: Math.max(0, there - step), top: 0 }[way];
        const what = { from };
        const sentAt = now();
        const reply = send();
        const mine = { what, sentAt, eventAt: Infinity, move: engine.lastSelectionMoveSentAt };
        turned = mine;
        const evt = await reply;
        mine.eventAt = now();
        if (evt.type !== 'SELECTION_CHANGED') return evt;
        /* In a note or a header Ctrl+Home goes to the start of that text. */
        if (way !== 'top' || evt.editing_story === undefined) show(what, sentAt);
        else if (turned === mine) turned = undefined;
        return evt;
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
    const host: RevealHost = { show, turn, hold, throughZoom };
    hosts.set(engine, host);
    /* A scroll made between the first command and its reply counts too. */
    onMount(() => watch(opts.viewport()));

    onCleanup(() => {
        if (hosts.get(engine) === host) hosts.delete(engine);
        cancelTimers();
        pending = undefined;
        jump = undefined;
        held = undefined;
        estimated = undefined;
        unwatch?.();
        unwatch = undefined;
        watched = undefined;
    });
}
