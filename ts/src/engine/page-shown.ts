/* Issue #1458 - a browser that has only just started may take a page's canvas into
 * a store that it can read but never shows: its graphics process was not up when the
 * engine drew the first letter. The engine paints and answers, typing works, and the
 * user looks at an empty page until a zoom gives the canvas another size.
 *
 * Only the document sees that, so it looks at its canvases once the first page is
 * painted, and has the pages painted on new stores while the paper is not there. A
 * start that goes well costs one look, about 2 ms. Free of the DOM for the unit
 * tests; `EditorCanvas` brings the looking. */
import { realTimers, type Timers } from './checkpoint-retry';

export interface PageView {
    /** Whether the browser has a painted page to show on every canvas. */
    shows(): boolean;
    /** Paint the pages on new stores. */
    repaint(): Promise<void>;
    /** Resolves as soon as the window is in view: hidden, it shows nothing. */
    inView(): Promise<void>;
    /** These canvases have gone. */
    gone(): boolean;
}

const LOOK_EVERY_MS = 50;

/** How long to wait for the page before each repaint, and behind the last one: about
 *  half a minute in all, for the slow start of a computer. */
export const WAITS_MS: readonly number[] = [250, 500, 1000, 2000, 4000, 8000, 16000];

/** Resolves once the page shows, or nobody waits for it any more.
 *  @returns how often the pages were painted on new stores; `undefined`: it did not
 *  help. */
export async function untilShown(
    page: PageView,
    timers: Timers = realTimers,
): Promise<number | undefined> {
    for (const [repaints, wait] of WAITS_MS.entries()) {
        if (repaints > 0) await page.repaint();
        for (let waited = 0; waited <= wait; waited += LOOK_EVERY_MS) {
            await page.inView();
            if (page.gone() || page.shows()) return repaints;
            await new Promise<void>((go) => timers.set(go, LOOK_EVERY_MS));
        }
    }
    return undefined;
}
