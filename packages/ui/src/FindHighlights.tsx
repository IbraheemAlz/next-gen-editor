/**
 * FindHighlights — the matches of the Navigation pane's search on ONE page
 * (issue #845), as a DOM overlay over its card: never drawn into the canvas.
 *
 * Mount one per page, inside the positioned page element that hosts the
 * page's `<canvas>`. It tells the session when the page is on screen, and
 * the session asks the engine for the matches of those pages only. The
 * current match is the document's selection, which the host draws itself.
 */
import { createEffect, createMemo, For, onCleanup, type Component } from 'solid-js';
import { createEditorState, deviceRatioFor, useEngine, type Rect } from '@nge/core';
import { findSessionOf } from './findSession';
import './FindHighlights.css';

export interface FindHighlightsProps {
    /** 0-based index of the page this overlay covers. */
    pageIdx: number;
}

export const FindHighlights: Component<FindHighlightsProps> = (props) => {
    const session = findSessionOf(useEngine());
    const state = createEditorState();
    let root: HTMLDivElement | undefined;

    const searching = createMemo(() => {
        const tab = session()?.tab();
        return tab === 'find' || tab === 'replace';
    });

    createEffect(() => {
        const find = session();
        const page = props.pageIdx;
        if (!searching() || find === undefined || root === undefined) return;
        const seen = new IntersectionObserver((entries) => {
            const last = entries[entries.length - 1];
            if (last) find.pageVisible(page, last.isIntersecting);
        });
        seen.observe(root);
        onCleanup(() => {
            seen.disconnect();
            find.pageVisible(page, false);
        });
    });

    const rects = createMemo<Rect[]>(() => {
        const drawn = session()?.highlights();
        const here = drawn?.pages.get(props.pageIdx);
        if (drawn === undefined || here === undefined) return [];
        const top = state.pageGeometry().tops[props.pageIdx] ?? 0;
        const selected = state.rects();
        const isSelected = (r: Rect): boolean =>
            selected.some(
                (s) =>
                    Math.abs(s.x - r.x) < 1 &&
                    Math.abs(s.y - top - r.y) < 1 &&
                    Math.abs(s.w - r.w) < 1,
            );
        /* Painted at the zoom they were asked at: follow the page card
           until the new ones are here. */
        const ratio =
            (deviceRatioFor(drawn.zoom, window.devicePixelRatio || 1) * drawn.zoom) / state.zoom();
        return here
            .filter((r) => !isSelected(r))
            .map((r) => ({ x: r.x / ratio, y: r.y / ratio, w: r.w / ratio, h: r.h / ratio }));
    });

    return (
        <div ref={(el) => (root = el)} class="nge-find-highlights" aria-hidden="true">
            <For each={rects()}>
                {(r) => (
                    <div
                        class="nge-find-highlight"
                        style={{
                            left: `${r.x}px`,
                            top: `${r.y}px`,
                            width: `${r.w}px`,
                            height: `${r.h}px`,
                        }}
                    />
                )}
            </For>
        </div>
    );
};
