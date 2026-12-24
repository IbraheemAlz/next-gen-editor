/* Issue #850 - which page is the user looking at?
 *
 * The status bar's "Page 3 of 12" names the caret's page as long as its line
 * can be seen: whoever writes the first words of page 2 is on page 2, however
 * much of page 1 still stands above them. Scrolled away from the caret it is
 * the page that shows the most of itself, the first of several that show
 * equally much (a small zoom fits whole pages).
 *
 * `pageAt` is pure and unit-tested; `createPageInView` feeds it from the
 * shell's viewport, at most once a frame. */
import { createEffect, createSignal, on, onCleanup, onMount, type Accessor } from 'solid-js';
import { offsetInViewport, pageIndexAt } from '@nge/core';
import type { EngineStore } from './engine-store';

/** One page's extent in the viewport's scroll content (CSS px). */
export interface PageExtent {
    top: number;
    height: number;
}

/** Two pages show "equally much" within this many CSS px. */
const TIE_PX = 1;

/** The caret's line in the viewport's scroll content (CSS px), and its page. */
export interface CaretLine extends PageExtent {
    page: number;
}

/** How much of `it` shows in `[viewTop, viewTop + viewHeight)`. */
const shown = (it: PageExtent, viewTop: number, viewHeight: number): number =>
    Math.min(it.top + it.height, viewTop + viewHeight) - Math.max(it.top, viewTop);

/** The index of the page the user is at. `undefined` when none is in view. */
export function pageAt(
    pages: readonly PageExtent[],
    viewTop: number,
    viewHeight: number,
    caret?: CaretLine,
): number | undefined {
    if (caret && shown(caret, viewTop, viewHeight) > 0) return caret.page;
    let best: number | undefined;
    let most = 0;
    pages.forEach((page, index) => {
        const shows = shown(page, viewTop, viewHeight);
        if (shows > most + (best === undefined ? 0 : TIE_PX)) {
            best = index;
            most = shows;
        }
    });
    return best;
}

/** The 1-based page in view. Must be created under a Solid owner. */
export function createPageInView(
    store: EngineStore,
    viewport: () => HTMLElement | undefined,
): Accessor<number | undefined> {
    const [page, setPage] = createSignal<number | undefined>(undefined);
    let frame: number | undefined;

    const measure = () => {
        frame = undefined;
        const view = viewport();
        const geometry = store.pageGeometry();
        const stack = view?.querySelector<HTMLElement>('.editor-pages');
        if (!view || !stack || !geometry) return;
        const base = offsetInViewport(stack, view).top;
        const caret = store.caret();
        /* The store's caret is in CSS px, the geometry in device px. */
        const onPage = caret && pageIndexAt(geometry, caret.y * geometry.ratio);
        const at = pageAt(
            geometry.tops.map((top, i) => ({
                top: base + top / geometry.ratio,
                height: (geometry.heights[i] ?? 0) / geometry.ratio,
            })),
            view.scrollTop,
            view.clientHeight,
            caret && onPage != null
                ? { page: onPage, top: base + caret.y, height: caret.h }
                : undefined,
        );
        setPage(at === undefined ? undefined : at + 1);
    };
    const schedule = () => {
        frame ??= requestAnimationFrame(measure);
    };

    createEffect(on([store.pageGeometry, store.caret], schedule));
    onMount(() => {
        const view = viewport();
        if (!view) return;
        view.addEventListener('scroll', schedule, { passive: true });
        const resized = new ResizeObserver(schedule);
        resized.observe(view);
        onCleanup(() => {
            view.removeEventListener('scroll', schedule);
            resized.disconnect();
        });
    });
    onCleanup(() => {
        if (frame !== undefined) cancelAnimationFrame(frame);
    });
    return page;
}
