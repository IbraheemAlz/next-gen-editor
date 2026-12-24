/* Issue #922 — which pages have a canvas and overlays.
 *
 * Every page keeps its card, so the scroll range and whatever is measured
 * against a card stay as they are. The canvas (3.5 MB of pixels at 100 %) and
 * the overlays, which listen to every engine event, exist only around the
 * view: with 500 of them an arrow key kept the main thread busy for longer
 * than the engine.
 *
 * `mountedPages` is pure and unit-tested; `createMountedPages` feeds it from
 * the shell's viewport. */
import { createEffect, createMemo, createSignal, on, onCleanup, onMount } from 'solid-js';
import { offsetInViewport, pageIndexAt } from '@nge/core';
import { selectedObject, type EngineStore } from './engine-store';

/** The first and the last page of a run of pages. */
export interface PageRange {
    first: number;
    last: number;
}

/** Page tops and heights, any unit, in document order. */
export interface PageStack {
    tops: readonly number[];
    heights: readonly number[];
}

/** A document of so many pages keeps them all. */
export const KEEP_ALL_UP_TO = 8;
/** Pages closer to the view than this many views are mounted ... */
const AHEAD_VIEWS = 1.5;
/** ... and stay until they are farther away than this. */
const KEEP_VIEWS = 3;

/** The pages that reach into `[top, bottom)`, else the one nearest to it. */
function pagesIn({ tops, heights }: PageStack, top: number, bottom: number): PageRange {
    let first = 0;
    while (first < tops.length - 1 && (tops[first] ?? 0) + (heights[first] ?? 0) <= top) first += 1;
    let last = first;
    while (last < tops.length - 1 && (tops[last + 1] ?? 0) < bottom) last += 1;
    return { first, last };
}

/** The pages to mount for a view of `height` at `top`, where `now` are. */
export function mountedPages(
    pages: PageStack,
    top: number,
    height: number,
    now?: PageRange,
): PageRange {
    const count = pages.tops.length;
    if (count <= KEEP_ALL_UP_TO) return { first: 0, last: Math.max(0, count - 1) };
    const around = (views: number): PageRange =>
        pagesIn(pages, top - views * height, top + (1 + views) * height);
    const near = around(AHEAD_VIEWS);
    if (!now) return near;
    const far = around(KEEP_VIEWS);
    const kept = { first: Math.max(now.first, far.first), last: Math.min(now.last, far.last) };
    if (kept.first > kept.last) return near;
    return { first: Math.min(near.first, kept.first), last: Math.max(near.last, kept.last) };
}

/** Whether page `idx` is mounted: it is near the view, or holds the caret or
 *  the selected picture (what a key does there is on its canvas before the view
 *  follows, and Tab scrolls to the handles). Must be created under a Solid
 *  owner. */
export function createMountedPages(
    store: EngineStore,
    viewport: () => HTMLElement | undefined,
): (idx: number) => boolean {
    const [range, setRange] = createSignal<PageRange>(
        { first: 0, last: KEEP_ALL_UP_TO - 1 },
        { equals: (a, b) => a.first === b.first && a.last === b.last },
    );
    const [caretPage, setCaretPage] = createSignal(0);
    /* A picture is selected before the engine's caret is there. */
    const picturePage = createMemo(() => {
        const geometry = store.pageGeometry();
        const im = selectedObject();
        return geometry && im && pageIndexAt(geometry, (im.rect.y + im.rect.h / 2) * geometry.ratio);
    });

    const measure = (): void => {
        const view = viewport();
        const geometry = store.pageGeometry();
        const stack = view?.querySelector<HTMLElement>('.editor-pages');
        if (!view || !stack || !geometry) return;
        const top = (view.scrollTop - offsetInViewport(stack, view).top) * geometry.ratio;
        setRange((now) => mountedPages(geometry, top, view.clientHeight * geometry.ratio, now));
    };

    createEffect(on(store.pageGeometry, measure));
    createEffect(() => {
        const geometry = store.pageGeometry();
        const caret = store.caret();
        if (geometry && caret) setCaretPage(pageIndexAt(geometry, caret.y * geometry.ratio) ?? 0);
    });
    onMount(() => {
        const view = viewport();
        if (!view) return;
        view.addEventListener('scroll', measure, { passive: true });
        const resized = new ResizeObserver(measure);
        resized.observe(view);
        onCleanup(() => {
            view.removeEventListener('scroll', measure);
            resized.disconnect();
        });
    });
    return (idx) =>
        (idx >= range().first && idx <= range().last) ||
        idx === caretPage() ||
        idx === picturePage();
}
