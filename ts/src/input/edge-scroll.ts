/* Issue #1448 — a drag held at the upper or lower edge of the view scrolls it,
 * the faster the further out the pointer is, and also while it rests.
 *
 * Two drags use it: the one that marks text (`pointer.ts`) and the one that
 * takes the selected text along (`text-drag-pointer.ts`). They say where the
 * pointer is (`follow`) and when the drag is over (`stop`). Behind every step
 * another place lies under the pointer, and they ask the engine for that one.
 * The next step waits for the answer: an engine with much to do slows the view
 * down, and no questions pile up. Rows picked from beside a table do not scroll
 * yet (#1358). */

/** How far inside the view its edge begins, in CSS px: less than a line. */
export const EDGE_PX = 12;
/** CSS px a second where the view ends, and at most: two pages. */
export const EDGE_SPEED = 240;
export const TOP_SPEED = 2400;
/** How far a hand that means no scrolling may stray from the press. */
export const STRAY_PX = 4;

/** The upper and the lower end of the view, in client px. */
export interface Ends {
    top: number;
    bottom: number;
}

/** CSS px a second, downwards positive, for a pointer at the height `y` that
 *  came down at `from`. A press that lies at the edge itself has to go on
 *  towards it: words are marked along the last line, too. */
export function edgeSpeed(y: number, from: number, { top, bottom }: Ends): number {
    const edge = Math.min(EDGE_PX, (bottom - top) / 4);
    const below = y - Math.max(bottom - edge, from + STRAY_PX);
    const above = Math.min(top + edge, from - STRAY_PX) - y;
    const out = Math.max(below, above);
    if (out <= 0) return 0;
    const speed = Math.min(EDGE_SPEED * (out / EDGE_PX) ** 2, TOP_SPEED);
    return below > 0 ? speed : -speed;
}

/** The height at which a pointer beyond the view counts for what it marks: at
 *  the edge, or lines nobody sees would be marked. */
export const seenHeight = (y: number, { top, bottom }: Ends): number =>
    Math.min(Math.max(y, top), bottom - 1);

/** What scrolls. */
export interface View {
    ends(): Ends;
    scrollBy(px: number): void;
}

/** The desk the page of `canvas` lies on. */
export function viewOf(canvas: Element): View {
    const desk = (): Element | null => canvas.closest('.editor-viewport');
    return {
        ends: () => {
            const el = desk();
            if (!el) return { top: -Infinity, bottom: Infinity };
            const { top } = el.getBoundingClientRect();
            return { top, bottom: top + el.clientHeight };
        },
        scrollBy: (px) => {
            const el = desk();
            if (el) el.scrollTop += px;
        },
    };
}

/** The frames of the browser, handed in: the unit test turns them itself. */
export interface Frames {
    request(step: (now: number) => void): number;
    cancel(frame: number): void;
}

const browserFrames: Frames = {
    request: (step) => requestAnimationFrame(step),
    cancel: (frame) => cancelAnimationFrame(frame),
};

/** No step covers more time, in ms: behind a pause the view goes on, it does
 *  not leap. */
export const LONGEST_STEP_MS = 50;

export interface EdgeScroll {
    /** The pointer of a drag that came down at the height `from` is here. Only
     *  the first button alone scrolls. */
    follow(e: { clientY: number; buttons: number }, from: number): void;
    /** The drag is over, or nobody hears the pointer any more. */
    stop(): void;
}

/** `again`: another place may lie under the pointer, ask for it. */
export function createEdgeScroll(
    view: View,
    again: () => unknown,
    frames: Frames = browserFrames,
): EdgeScroll {
    let at: { y: number; from: number } | undefined;
    let frame: number | undefined;
    let asking = false;
    /* When the last step was, and what it left over of a px. */
    let before: number | undefined;
    let rest = 0;

    const speed = (): number => (at ? edgeSpeed(at.y, at.from, view.ends()) : 0);
    const next = (): void => {
        if (asking || frame !== undefined) return;
        if (speed() === 0) {
            before = undefined;
            rest = 0;
        } else {
            frame = frames.request((now) => void step(now));
        }
    };
    const step = async (now: number): Promise<void> => {
        frame = undefined;
        const ms = Math.min(now - (before ?? now), LONGEST_STEP_MS);
        before = now;
        rest += (speed() * ms) / 1000;
        const px = Math.trunc(rest);
        rest -= px;
        if (px !== 0) view.scrollBy(px);
        asking = true;
        try {
            await again();
        } finally {
            asking = false;
        }
        next();
    };
    const stop = (): void => {
        at = undefined;
        if (frame !== undefined) frames.cancel(frame);
        frame = undefined;
        before = undefined;
        rest = 0;
    };

    return {
        follow: (e, from) => {
            if (e.buttons !== 1) return stop();
            at = { y: e.clientY, from };
            next();
        },
        stop,
    };
}
