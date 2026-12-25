/* What the page does with a selection the engine has told it, wherever it hears of it: at
 * the pointer, or behind a restart. */
import type { Command, Event } from './types';

/** Issues #862 / #1490 - whether a press hit a check box, says its answer (`told`). */
export function hitsBox(told: Event | undefined): boolean {
    const hit = told?.type === 'SELECTION_CHANGED' ? told.control : undefined;
    return hit?.clicked === true && hit.kind.type === 'CHECK_BOX';
}

/** Issue #1464 - puts the cursor behind what is selected (`told`), for text that is not
 *  meant to take its place. An object keeps it as it is, and so does an equation; the
 *  prompt of a control is there to be typed over. */
export function behindSelection(told: Event | undefined): Command | undefined {
    if (told?.type !== 'SELECTION_CHANGED' || told.control?.placeholder) return undefined;
    const { kind } = told.selection_kind;
    if (kind !== 'LINEAR' && kind !== 'TABLE_CELLS') return undefined;
    const { start, end } = told.range;
    if (JSON.stringify(start) === JSON.stringify(end)) return undefined;
    return { type: 'SET_SELECTION', range: { start: end, end }, caret: end };
}
