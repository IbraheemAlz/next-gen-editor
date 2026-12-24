/**
 * ChangeBars — issue #47: the bars beside changed lines, over one page. The
 * engine paints them; this is what a click on one meets, as in Word: it shows
 * the changes, or puts them away again (All Markup and Simple Markup in turn).
 *
 * Mount one per page, inside the positioned page element. The view menu is the
 * keyboard's way to the same, so a bar is none.
 */
import { createMemo, For, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, deviceRatioFor } from '@nge/core';
import { t } from './language';
import './ChangeBars.css';

export interface ChangeBarsProps {
    /** The page, from 0. */
    pageIdx: number;
}

/** CSS px a click may miss the bar by, on either side. */
const REACH = 5;

export const ChangeBars: Component<ChangeBarsProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const bars = createMemo(() => {
        const rects = state.changeBars(props.pageIdx);
        const top = state.pageGeometry().tops[props.pageIdx];
        if (rects.length === 0 || top === undefined) return [];
        const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
        return rects.map((r) => ({
            left: r.x / ratio - REACH,
            top: (r.y - top) / ratio,
            width: r.w / ratio + 2 * REACH,
            height: r.h / ratio,
        }));
    });
    const marked = () => state.markupView() === 'ALL_MARKUP';

    return (
        <div class="nge-change-bars" aria-hidden="true">
            <For each={bars()}>
                {(bar) => (
                    <div
                        class="nge-change-bar"
                        title={t(marked() ? 'Hide the changes' : 'Show the changes')}
                        style={{
                            left: `${bar.left}px`,
                            top: `${bar.top}px`,
                            width: `${bar.width}px`,
                            height: `${bar.height}px`,
                        }}
                        /* The caret stays, and the typing with it. */
                        onPointerDown={(e) => e.preventDefault()}
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() =>
                            void cmd.setMarkupView(marked() ? 'SIMPLE_MARKUP' : 'ALL_MARKUP')
                        }
                    />
                )}
            </For>
        </div>
    );
};
