/**
 * Issue #280 / #737 — the Fit-width zoom: the pure parts (no DOM, no Solid;
 * unit-tested in `fitWidth.test.ts`). `ZoomControls.tsx` wires them to the
 * viewport, the engine zoom and the `ResizeObserver`.
 *
 * Two things went wrong in the first version, both about believing a
 * measurement that was a moment out of date:
 *
 *  1. The page's 100 % width was `page card width ÷ zoom signal`. The card
 *     is resized by the repaint's `PAINTED`, the zoom signal by the zoom's
 *     reply: after a zoom there is a window where one is new and the other
 *     old, a refit inside it divides a 794 px card by a 128 % zoom and
 *     asks for 163 %. The width now comes from the engine's page size
 *     (`createEditorState().pageWidthAt100`, `@nge/core` `pageWidth.ts`),
 *     which never looks at the DOM — {@link fitZoomFor} takes the viewport's
 *     width and that number and nothing else.
 *  2. "Already asked for this zoom, its reply is in flight" was a single
 *     `target` that was never cleared, so once the mode had asked for a
 *     wrong zoom it swallowed the corrective ask with the same value for
 *     as long as the mode lived. {@link FitRequestLedger} keeps the asks
 *     that are really in flight, drops each one when its zoom lands (or its
 *     dispatch settles without landing) and compares a new fit with the
 *     zoom the engine will END on, not with a stale target.
 */

export const MIN_ZOOM = 0.25;
export const MAX_ZOOM = 4.0;

export function clampZoom(s: number): number {
    return Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, s));
}

/** A4 portrait width in CSS px at 100 % (595.3 pt × 96/72) — the fit
 *  fallback before the engine has reported a page width. */
export const A4_WIDTH_CSS = (595.3 * 96) / 72;

/** Two zooms closer than this are the same zoom (the engine's zoom is
 *  rounded to four decimals, a fit to two). */
const SAME_ZOOM = 0.005;

export function sameZoom(a: number, b: number): boolean {
    return Math.abs(a - b) < SAME_ZOOM;
}

/**
 * The zoom at which page 0 fills `avail` CSS px (the viewport's content
 * width: padding excluded, vertical scrollbar excluded via `clientWidth`),
 * floored to a whole percent so the page never overflows horizontally.
 * `pageWidth100` is the page's width at 100 % — the engine's, see above;
 * `undefined` (no paginated paint yet) falls back to A4 portrait. `null`
 * when there is no width to fit into.
 */
export function fitZoomFor(avail: number, pageWidth100: number | undefined): number | null {
    if (!(avail > 0)) return null;
    const page = pageWidth100 !== undefined && pageWidth100 > 0 ? pageWidth100 : A4_WIDTH_CSS;
    return clampZoom(Math.floor((avail / page) * 100) / 100);
}

/** One zoom the Fit mode asked the engine for. */
export interface FitRequest {
    readonly zoom: number;
}

/**
 * The Fit-width mode's book-keeping of what it has asked the engine for.
 *
 * Replies arrive in the order the asks were sent (one worker queue), so the
 * ledger is a FIFO of the asks whose zoom has not landed yet:
 *
 *  - {@link plan} decides whether a fit needs a new ask, comparing it with
 *    the zoom the engine will END on (the newest ask, else the zoom it is
 *    at). A fit equal to that is a no-op (the observer's initial callback
 *    right after the first fit); a fit that DIFFERS is asked even while an
 *    older ask is still in flight (a resize that continues past the first
 *    reply), and the replies then land in order.
 *  - {@link landed} is called with every new engine zoom. A zoom that
 *    completes an ask (that ask and every older one are done) is the mode's
 *    own and keeps it on; anything else came from another control and ends
 *    the mode. Only the asks still in flight are remembered: a landed ask
 *    is gone, so a later fit with the same value is a real ask again.
 *  - {@link settle} is called when an ask's dispatch is over. An ask the
 *    engine refused / clamped to the zoom it already had / a trapped worker
 *    never lands; settling drops it, or it would hold the mode's
 *    "the engine will end on X" belief for ever.
 *
 * `held` is the zoom the mode last knew the engine to be at, so a foreign
 * zoom is told apart from "nothing asked yet".
 */
export class FitRequestLedger {
    private pending: FitRequest[] = [];
    private held: number | undefined;

    /** The asks still in flight, oldest first (for tests and diagnostics). */
    inFlight(): readonly FitRequest[] {
        return this.pending;
    }

    /**
     * A fit computed `z` while the engine's zoom is `current`: the ask to
     * send, or `null` when the engine already is (or is about to be) there.
     */
    plan(z: number, current: number): FitRequest | null {
        const ends = this.pending.length > 0 ? this.pending[this.pending.length - 1]!.zoom : current;
        if (sameZoom(z, ends)) {
            if (this.pending.length === 0) this.held = current;
            return null;
        }
        if (this.held === undefined) this.held = current;
        const req: FitRequest = { zoom: z };
        this.pending.push(req);
        return req;
    }

    /** The engine's zoom became `z`. `true`: the mode's own zoom (stay in
     *  the mode); `false`: another control's (leave it). */
    landed(z: number): boolean {
        const i = this.pending.findIndex((r) => sameZoom(r.zoom, z));
        if (i >= 0) {
            this.pending.splice(0, i + 1);
            this.held = z;
            return true;
        }
        /* The mode has not asked for anything yet (no viewport to fit into):
           there is no zoom of its own to defend. */
        return this.held === undefined;
    }

    /** `req`'s dispatch is over (its reply arrived, or it was refused /
     *  abandoned). Whether or not its zoom landed, it is no longer in
     *  flight. */
    settle(req: FitRequest): void {
        const i = this.pending.indexOf(req);
        if (i >= 0) this.pending.splice(i, 1);
    }

    /** Leave the mode: forget everything. */
    reset(): void {
        this.pending = [];
        this.held = undefined;
    }
}
