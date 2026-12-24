import { describe, expect, it } from 'vitest';
import type { TableCells } from './createTableTools';
import { proposedSplit, typedSplit } from './splitCellsForm';

const cells = (rows: number, cols: number, multi: boolean): TableCells => ({
    tablePath: { steps: [] },
    top: 2,
    left: 1,
    bottom: 1 + rows,
    right: cols,
    multi,
});

describe('Split Cells (issue #1355)', () => {
    it('starts with two columns, a merged cell with what it covers', () => {
        expect(proposedSplit(cells(1, 1, false), false)).toEqual({ cols: 2, rows: 1 });
        expect(proposedSplit(cells(2, 3, false), false)).toEqual({ cols: 3, rows: 2 });
        expect(proposedSplit(cells(2, 3, true), true)).toEqual({ cols: 6, rows: 2 });
        expect(proposedSplit(cells(2, 3, true), false)).toEqual({ cols: 2, rows: 1 });
        expect(proposedSplit(cells(1, 40, true), true)).toEqual({ cols: 63, rows: 1 });
    });

    it('takes any number of rows for a cell in one row, a divisor of the rows of a taller one', () => {
        expect(typedSplit(cells(1, 1, false), false, '3', '7')).toEqual({ cols: 3, rows: 7 });
        for (const [one, joined] of [
            [false, false],
            [true, true],
        ] as const) {
            const tall = cells(6, 2, one);
            for (const rows of ['1', '2', '3', '6']) {
                expect(typedSplit(tall, joined, '2', rows)).toEqual({ cols: 2, rows: Number(rows) });
            }
            for (const rows of ['4', '5', '7', '12']) {
                expect(typedSplit(tall, joined, '2', rows)).toEqual({
                    refusal: 'Possible numbers of rows for this cell: 1, 2, 3 and 6.',
                });
            }
        }
        /* Each for itself. */
        expect(typedSplit(cells(3, 2, true), false, '1', '2')).toEqual({ cols: 1, rows: 2 });
        expect(typedSplit(cells(1, 1, false), false, '0', '2')).toHaveProperty('refusal');
    });
});
