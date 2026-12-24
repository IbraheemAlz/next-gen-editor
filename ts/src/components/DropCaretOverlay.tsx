/* Issue #1239 — where dragged text would go in: a line as high as the letters
 * there, which does not blink. A picture only, the canvas has the pointer
 * (`input/text-drag-pointer.ts`); the caret and the selection stay as they
 * are. */
import { Show } from 'solid-js';
import { dropCaret } from '../input/text-drag-pointer';
import type { EngineStore } from '../state/engine-store';
import { boxStyle, onPage } from './overlay-box';

export function DropCaretOverlay(props: { store: EngineStore; pageIdx: number }) {
    const here = () => {
        const caret = dropCaret();
        if (!caret || !onPage(props.store, props.pageIdx, caret)) return undefined;
        return boxStyle({ ...caret, y: caret.y - props.store.pageTopCss(props.pageIdx) });
    };
    return (
        <Show when={here()}>
            {(box) => <div class="drop-caret" aria-hidden="true" style={box()} />}
        </Show>
    );
}
