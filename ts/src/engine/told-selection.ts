/* What the page does next with a selection the engine has told it, wherever it hears of
 * it: at the pointer, or behind a restart, when a click is run again. */
import type { Command, Event } from './types';

/** Issue #862 - a click on a check box ticks it. The press only selects the box and its
 *  answer (`told`) says so; the tick is a command of its own. It names the box, so whatever
 *  was typed in between cannot send it astray. */
export function tickOf(told: Event | undefined): Command | undefined {
    const box = told?.type === 'SELECTION_CHANGED' ? told.control : undefined;
    if (!box?.clicked || box.kind.type !== 'CHECK_BOX') return undefined;
    return { type: 'SET_CONTROL_VALUE', at: box.range.start, value: { type: 'CHECK' } };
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
