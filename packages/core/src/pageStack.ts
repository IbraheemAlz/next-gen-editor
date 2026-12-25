/**
 * Issue #850 — which page of the paginated document is a point on, and how
 * many pages are there?
 *
 * `PAINTED` reports every laid-out page's absolute top and height in
 * document device px, the space of the caret. Pure (unit-tested): the page
 * counter reads it (`createEditorState().pageCount()` / `caretPage()`), and so
 * does the scroll that shows a page from its top (`caretReveal.ts`).
 */

/** Per-page tops and heights, index-aligned (`EditorState.pageGeometry`). */
export interface PageStack {
    readonly tops: readonly number[];
    readonly heights: readonly number[];
}

/** How many pages the document has, as far as it is laid out. */
export interface PageCount {
    /** Pages laid out so far. */
    laid: number;
    /** Whether that is all of them. `false`: the engine lays out only what
     *  the view has needed, the document has at least this many pages. */
    complete: boolean;
    /** How many the document has, where that is known though not all are laid
     *  out now: a zoom lays out what is in view and changes no page (#1475). */
    total?: number | undefined;
}

/** Issue #1475 — what a user is told of the pages: all of them as soon as their
 *  number is known, else those laid out so far. */
export function documentPages(count: PageCount | undefined): PageCount | undefined {
    return count?.total === undefined ? count : { laid: count.total, complete: true };
}

/** Rounding slack (device px) between a caret and its page's edge. */
const EDGE_EPSILON_PX = 0.5;

/** Index of the page `y` is on: the last one that starts at or above it (a
 *  point in the gap below a page belongs to that page; one above the first
 *  page to the first). `undefined` before anything is laid out. */
export function pageIndexAt(pages: PageStack, y: number): number | undefined {
    if (pages.tops.length === 0 || !Number.isFinite(y)) return undefined;
    let lo = 0;
    let hi = pages.tops.length - 1;
    while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        if ((pages.tops[mid] ?? Infinity) <= y + EDGE_EPSILON_PX) lo = mid;
        else hi = mid - 1;
    }
    return lo;
}

/** Whether `y` lies on page `index` itself — `false` for a point below the
 *  last page this geometry knows (a page laid out but not painted yet). */
export function isOnPage(pages: PageStack, index: number, y: number): boolean {
    const top = pages.tops[index];
    const height = pages.heights[index];
    if (top === undefined || height === undefined) return false;
    return y >= top - EDGE_EPSILON_PX && y <= top + height + EDGE_EPSILON_PX;
}
