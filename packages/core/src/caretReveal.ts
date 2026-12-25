/**
 * Issue #387 — keeping the caret visible in the scrolling viewport.
 *
 * Pure geometry (no DOM at import time, unit-tested) plus the one DOM
 * helper that applies it. `createCaretReveal` wires these to the engine's
 * `SELECTION_CHANGED.reveal_caret` stamp; `EditorSurface` and the
 * reference shell both use it.
 */
import { isOnPage, pageIndexAt, type PageStack } from './pageStack';

/** MIRROR of the engine's `MAX_PAINT_SCALE` (`crates/engine-wasm`): the
 *  ceiling on device px per layout pt a zoom may push the backing store
 *  to (issue #280). */
export const MAX_PAINT_SCALE = 4;

/** CSS px per layout pt: the shell seeds the engine scale with
 *  `devicePixelRatio × 96/72`. */
export const SCREEN_DPI_SCALE = 96 / 72;

/** Breathing room (CSS px) kept between a revealed caret and the
 *  viewport edge, so the line above / below stays readable. */
export const CARET_REVEAL_MARGIN_PX = 32;

/**
 * Engine device px per CSS px at user zoom `zoom` on a `dpr` display —
 * `dpr` until the paint-scale cap bites, then smaller (the capped bitmap
 * is stretched to the zoomed CSS size). Mirrors the engine's
 * `compose_paint_scale` and the reference shell's `deviceRatioFor`.
 */
export function deviceRatioFor(zoom: number, dpr: number): number {
    const z = zoom > 0 ? zoom : 1;
    const d = dpr > 0 ? dpr : 1;
    const base = d * SCREEN_DPI_SCALE;
    const scale = Math.min(base * z, Math.max(MAX_PAINT_SCALE, base));
    return scale / (SCREEN_DPI_SCALE * z);
}

/** The scroll state of a viewport (an `HTMLElement` satisfies it). */
export interface ScrollView {
    scrollTop: number;
    /** 0 at the right end of a right-to-left view, and negative left of it. */
    scrollLeft: number;
    clientWidth: number;
    clientHeight: number;
    /** The size of the content; without it the browser finds the far end. */
    scrollWidth?: number;
    scrollHeight?: number;
}

/** A box in the viewport's scroll-content coordinates (CSS px from the
 *  content's top-left, i.e. independent of the current scroll offset). */
export interface ViewBox {
    top: number;
    left: number;
    width: number;
    height: number;
    /** Its page is not on screen yet, so this is only about where it will
     *  be: the reveal looks again after the next paint. */
    estimated?: boolean;
}

/**
 * The scroll offsets that bring `box` into view with `margin` of
 * breathing room, scrolling as little as possible on each axis (a box
 * already inside the margin-inset view does not move it), or `null` when
 * no scroll is needed or possible. A box taller / wider than the inset view
 * aligns its top / left edge. Offsets stay where the view can scroll to: a
 * right-to-left one goes from its right end (0) to the left, and only there
 * can a box stand at a negative place.
 */
export function revealScroll(
    view: ScrollView,
    box: ViewBox,
    margin: number = CARET_REVEAL_MARGIN_PX,
): { top: number; left: number } | null {
    const axis = (
        pos: number,
        size: number,
        scroll: number,
        client: number,
        content = Infinity,
    ): number => {
        const far = Math.max(0, content - client);
        const [least, most] = scroll < 0 || pos < 0 ? [-far, 0] : [0, far];
        const reach = (to: number): number => Math.min(most, Math.max(least, to));
        const m = Math.max(0, Math.min(margin, (client - size) / 2));
        if (pos - m < scroll) return reach(pos - m);
        if (pos + size + m > scroll + client) {
            return reach(size + 2 * m > client ? pos - m : pos + size + m - client);
        }
        return scroll;
    };
    if (!(view.clientHeight > 0) || !(view.clientWidth > 0)) return null;
    const { scrollWidth, scrollHeight } = view;
    const top = axis(box.top, box.height, view.scrollTop, view.clientHeight, scrollHeight);
    const left = axis(box.left, box.width, view.scrollLeft, view.clientWidth, scrollWidth);
    if (Math.abs(top - view.scrollTop) < 0.5 && Math.abs(left - view.scrollLeft) < 0.5) {
        return null;
    }
    return { top, left };
}

/**
 * Issue #1451 — what to bring into view of text that an edit leaves selected (an
 * Undo, a sort), `first` and `last` being its first and its last line: all of
 * it where it fits. Of more than that the view stays while a line shows
 * (`undefined`), and goes to where it begins when none does.
 */
export function selectionBox(
    view: ScrollView,
    first: ViewBox,
    last: ViewBox,
    margin: number = CARET_REVEAL_MARGIN_PX,
): ViewBox | undefined {
    const bottom = last.top + last.height;
    const seen =
        Math.min(bottom, view.scrollTop + view.clientHeight) - Math.max(first.top, view.scrollTop);
    const whole = bottom - first.top + 2 * margin <= view.clientHeight;
    if (!whole && seen >= Math.min(first.height, view.clientHeight)) return undefined;
    /* Sideways the end of the line that is nearer will do. */
    const left = Math.min(
        Math.max(first.left, view.scrollLeft + margin),
        first.left + first.width,
    );
    return { ...first, left, width: 0, height: whole ? bottom - first.top : first.height };
}

/** Room (CSS px) kept above a page shown from its top, so its edge — the
 *  sign that this is where the page starts — stays in view. */
export const PAGE_TOP_GAP_PX = 16;

/**
 * Issue #850 — the scroll offsets that show the page holding the caret from
 * its top ("Go to page" lands on a page's first line; a minimal reveal would
 * leave that line at the bottom edge of the view and the page below it).
 *
 * `caret` and `pages` are engine coordinates (document device px); `box` is
 * the same caret in the viewport's scroll content, so the two together say
 * where the page's top is there, whatever the zoom. A first line that starts
 * further down the page than the view is tall still ends up visible: the
 * caret goes before the page's top edge. `undefined` while the page that
 * holds the caret is not among `pages` (it was laid out by this very
 * command and its paint has not arrived).
 */
export function pageTopScroll(
    view: ScrollView,
    caret: { y: number; h: number },
    box: ViewBox,
    pages: PageStack,
    margin: number = CARET_REVEAL_MARGIN_PX,
): { top: number; left: number } | undefined {
    const page = pageIndexAt(pages, caret.y);
    if (page === undefined || !isOnPage(pages, page, caret.y) || !(caret.h > 0)) return undefined;
    const perDevicePx = box.height / caret.h;
    const pageTop = box.top - (caret.y - (pages.tops[page] ?? 0)) * perDevicePx;
    return windowAt(view, pageTop - PAGE_TOP_GAP_PX, box, margin);
}

/** How far (CSS px) under the view's upper edge a jump puts the line it goes
 *  to. Measured in Word for the web on 2026-12-24: 110 to 115 px in a view
 *  735 px high. */
export const PLACE_TOP_GAP_PX = 112;

/**
 * Issue #1092 — the scroll offsets that put the caret's line near the top of
 * the view: where a jump (a link to a place, a heading, a bookmark) shows its
 * target, so that what it is about stands below it. Also when the line is in
 * view already. A low window keeps at most a quarter of its height above the
 * line; at the end of the document the line stays as high as it gets.
 */
export function placeTopScroll(
    view: ScrollView,
    box: ViewBox,
    margin: number = CARET_REVEAL_MARGIN_PX,
): { top: number; left: number } {
    const above = Math.min(PLACE_TOP_GAP_PX, view.clientHeight / 4);
    return windowAt(view, box.top - above, box, margin);
}

/** The scroll offsets of a window that begins at `top`, or as near to it as
 *  the view goes and `box` is still in it. */
export function windowAt(
    view: ScrollView,
    top: number,
    box: ViewBox,
    margin: number = CARET_REVEAL_MARGIN_PX,
): { top: number; left: number } {
    const last = Math.max(0, (view.scrollHeight ?? Infinity) - view.clientHeight);
    const from = Math.min(last, Math.max(0, top));
    const kept = revealScroll({ ...ofView(view), scrollTop: from }, box, margin);
    return { top: kept?.top ?? from, left: kept?.left ?? view.scrollLeft };
}

/** The numbers of a view: an `HTMLElement`'s live on its prototype, where a
 *  spread does not reach them. */
function ofView(v: ScrollView): ScrollView {
    const { scrollTop, scrollLeft, clientWidth, clientHeight, scrollWidth, scrollHeight } = v;
    return {
        scrollTop,
        scrollLeft,
        clientWidth,
        clientHeight,
        ...(scrollWidth === undefined ? {} : { scrollWidth }),
        ...(scrollHeight === undefined ? {} : { scrollHeight }),
    };
}

/**
 * Issue #557 — where a `SELECTION_CHANGED` left the caret, as far as the
 * reveal is concerned: its rect (device px), the story it is in, and the
 * document revision it was laid out against.
 */
export interface CaretPlacement {
    x: number;
    y: number;
    h: number;
    /** A stable key of `editing_story` (`''` for the body). */
    story: string;
    /** `document_revision`; `undefined` from an engine that predates it. */
    revision: number | undefined;
}

/**
 * Issue #557 (clean-room memo §11) — the caret is scrolled into view only
 * when it MOVED: a reveal-bearing reply that leaves the caret exactly where
 * the previous one did (an arrow press at the end of the document, a
 * programmatic move onto the caret itself) keeps the view, so a user who
 * scrolled away is not yanked back. Moved = another rect or story, or an
 * edit since the last reply (the document changed under the caret and its
 * line was laid out again — Word brings the caret back on every edit). The
 * first placement always counts as a move.
 */
export function caretMoved(prev: CaretPlacement | undefined, next: CaretPlacement): boolean {
    if (!prev) return true;
    const same = (a: number, b: number): boolean => Math.abs(a - b) < 0.5;
    return (
        !same(prev.x, next.x) ||
        !same(prev.y, next.y) ||
        !same(prev.h, next.h) ||
        prev.story !== next.story ||
        prev.revision !== next.revision
    );
}

/** Scroll `viewport` (minimally) so `box` is visible; `true` when it
 *  scrolled. */
export function keepBoxVisible(
    viewport: HTMLElement,
    box: ViewBox,
    margin: number = CARET_REVEAL_MARGIN_PX,
): boolean {
    const next = revealScroll(viewport, box, margin);
    if (!next) return false;
    viewport.scrollTop = next.top;
    viewport.scrollLeft = next.left;
    return true;
}

/** `el`'s top-left in `viewport`'s scroll-content coordinates. */
export function offsetInViewport(
    el: Element,
    viewport: HTMLElement,
): { top: number; left: number } {
    const r = el.getBoundingClientRect();
    const v = viewport.getBoundingClientRect();
    return {
        top: r.top - v.top - viewport.clientTop + viewport.scrollTop,
        left: r.left - v.left - viewport.clientLeft + viewport.scrollLeft,
    };
}
