/**
 * FindHighlights — the matches of the Navigation pane's search on ONE page
 * (issue #845), as a DOM overlay over its card: never drawn into the canvas.
 *
 * Mount one per page, inside the positioned page element that hosts the
 * page's `<canvas>`. It tells the session when the page is on screen, and
 * the session asks the engine for the matches of those pages only. The
 * current match is the document's selection, which the host draws itself; in a
 * field, which is always selected as a whole, it is marked here (issue #1040).
 * It reads nothing but the session: a long document has hundreds of these,
 * and none may listen to every engine event.
 */
import { createEffect, createMemo, For, onCleanup, type Component } from 'solid-js';
import { useEngine } from '@nge/core';
import { findSessionOf, type Highlight } from './findSession';
import './FindHighlights.css';

export interface FindHighlightsProps {
    /** 0-based index of the page this overlay covers. */
    pageIdx: number;
}

export const FindHighlights: Component<FindHighlightsProps> = (props) => {
    const session = findSessionOf(useEngine());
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

    const rects = createMemo<Highlight[]>(
        () => session()?.highlights(props.pageIdx, window.devicePixelRatio || 1) ?? [],
    );

    return (
        <div ref={(el) => (root = el)} class="nge-find-highlights" aria-hidden="true">
            <For each={rects()}>
                {(r) => (
                    <div
                        class="nge-find-highlight"
                        classList={{ 'nge-find-highlight--current': r.current }}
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
