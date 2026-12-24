/* Issue #1175 — what a page shows of the pointer's work on a table: the line
 * that is being dragged, the bar over what a press beside the table picks, the
 * square that picks all of it. Pictures only: the canvas takes the press
 * (`input/table-pointer.ts`), and the keyboard selects cells with Shift and
 * the arrows. */
import { Show } from 'solid-js';
import { tableMarks } from '../input/table-pointer';
import type { Box } from '../state/table-lines';

const at = (box: Box) => ({
    left: `${box.left}px`,
    top: `${box.top}px`,
    width: `${box.width}px`,
    height: `${box.height}px`,
});

export function TableLinesOverlay(props: { pageIdx: number }) {
    return (
        <Show when={tableMarks(props.pageIdx)}>
            {(marks) => (
                <div class="table-marks" aria-hidden="true">
                    <Show when={marks().guide}>
                        {(box) => (
                            <div
                                class="table-guide"
                                classList={{ 'table-guide--level': box().height === 0 }}
                                style={at(box())}
                            />
                        )}
                    </Show>
                    <Show when={marks().bar}>
                        {(box) => <div class="table-bar" style={at(box())} />}
                    </Show>
                    <Show when={marks().handle}>
                        {(box) => (
                            <svg class="table-handle" viewBox="0 0 16 16" style={at(box())}>
                                <rect x="1.5" y="1.5" width="13" height="13" rx="2" />
                                <path d="M8 4v8M4 8h8M6.6 5.4 8 4l1.4 1.4M6.6 10.6 8 12l1.4-1.4M5.4 6.6 4 8l1.4 1.4M10.6 6.6 12 8l-1.4 1.4" />
                            </svg>
                        )}
                    </Show>
                </div>
            )}
        </Show>
    );
}
