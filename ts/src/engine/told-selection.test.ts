/* Issues #862 / #1464 / #1465 - what follows from a selection the engine tells. */
import { describe, expect, it } from 'vitest';
import { behindSelection, tickOf } from './told-selection';
import type { Event } from './types';

const at = (block: number, offset: number) => ({ path: { steps: [{ Block: block }] }, offset });
const told = (from: number, to: number, more: object = {}): Event =>
    ({
        type: 'SELECTION_CHANGED',
        range: { start: at(0, from), end: at(0, to) },
        selection_kind: { kind: 'LINEAR' },
        ...more,
    }) as unknown as Event;
const control = (more: object) => ({
    control: {
        kind: { type: 'CHECK_BOX', checked: false },
        range: { start: at(0, 7), end: at(0, 10) },
        clicked: true,
        placeholder: false,
        ...more,
    },
});

describe('tickOf', () => {
    it('ticks the box that was clicked, wherever the cursor is by then', () => {
        expect(tickOf(told(7, 10, control({})))).toEqual({
            type: 'SET_CONTROL_VALUE',
            at: at(0, 7),
            value: { type: 'CHECK' },
        });
    });

    it('nothing else: not a box an arrow key came to, no list, no text, no answer', () => {
        for (const evt of [
            told(7, 10, control({ clicked: false })),
            told(7, 10, control({ kind: { type: 'DATE' } })),
            told(3, 3),
            { type: 'ERROR', message: '' } as Event,
            undefined,
        ]) {
            expect(tickOf(evt)).toBeUndefined();
        }
    });
});

describe('behindSelection', () => {
    it.each(['LINEAR', 'TABLE_CELLS'])('goes behind what is selected: %s', (kind) => {
        expect(behindSelection(told(2, 5, { selection_kind: { kind } }))).toEqual({
            type: 'SET_SELECTION',
            range: { start: at(0, 5), end: at(0, 5) },
            caret: at(0, 5),
        });
    });

    it('leaves alone what a letter does not take the place of, or is meant to', () => {
        for (const evt of [
            told(4, 4),
            told(4, 5, { selection_kind: { kind: 'OBJECT' } }),
            told(4, 5, { selection_kind: { kind: 'EQUATION' } }),
            told(4, 9, control({ placeholder: true, clicked: false })),
            undefined,
        ]) {
            expect(behindSelection(evt)).toBeUndefined();
        }
    });
});
