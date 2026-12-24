/* Issue #850 - which page is the user looking at?
 *
 * The status bar's "Page 3 of 12" follows the view, as Word's does: the
 * page that shows the most of itself. When several show equally much (a
 * small zoom fits whole pages) it is the caret's page if that is one of
 * them, so "go to page 12" at 25 % reads 12 and not the page above it, else
 * the first.
 *
 * `pageShownMost` is pure and unit-tested; `createPageInView` feeds it from
 * the shell's viewport, at most once a frame. */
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

/** The index of the page that shows the most of itself in
 *  `[viewTop, viewTop + viewHeight)`; `caretIndex` breaks a tie. `undefined`
 *  when no page is in view. */
export function pageShownMost(
    pages: readonly PageExtent[],
    viewTop: number,
    viewHeight: number,
    caretIndex?: number,
): number | undefined {
    const bottom = viewTop + viewHeight;
    let best: number | undefined;
    let most = 0;
    let caretShows = 0;
    pages.forEach((page, index) => {
        const shows = Math.min(page.top + page.height, bottom) - Math.max(page.top, viewTop);
        if (index === caretIndex) caretShows = shows;
        if (shows > most + (best === undefined ? 0 : TIE_PX)) {
            best = index;
            most = shows;
        }
    });
    if (best !== undefined && caretIndex !== undefined && caretShows >= most - TIE_PX) {
        return caretIndex;
    }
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
        const shown = pageShownMost(
            geometry.tops.map((top, i) => ({
                top: base + top / geometry.ratio,
                height: (geometry.heights[i] ?? 0) / geometry.ratio,
            })),
            view.scrollTop,
            view.clientHeight,
            /* The store's caret is in CSS px, the geometry in device px. */
            caret ? pageIndexAt(geometry, caret.y * geometry.ratio) : undefined,
        );
        setPage(shown === undefined ? undefined : shown + 1);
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
