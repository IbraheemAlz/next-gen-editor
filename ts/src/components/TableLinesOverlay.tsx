/* Issue #1175 — what a page shows of the pointer's work on a table: the line
 * that is being dragged. */
import { Show } from 'solid-js';
import { tableGuide } from '../input/table-pointer';

export function TableLinesOverlay(props: { pageIdx: number }) {
    return (
        <Show when={tableGuide(props.pageIdx)}>
            {(g) => (
                <div
                    class="table-guide"
                    classList={{ 'table-guide--level': !g().upright }}
                    aria-hidden="true"
                    style={
                        g().upright
                            ? {
                                  left: `${g().at}px`,
                                  top: `${g().from}px`,
                                  height: `${g().to - g().from}px`,
                              }
                            : {
                                  top: `${g().at}px`,
                                  left: `${g().from}px`,
                                  width: `${g().to - g().from}px`,
                              }
                    }
                />
            )}
        </Show>
    );
}
