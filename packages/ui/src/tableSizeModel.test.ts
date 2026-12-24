import { describe, expect, it } from 'vitest';
import { GRID, moveInGrid, sizeName, typedSize } from './tableSizeModel';

describe('Insert > Table (issue #1049)', () => {
    it('walks the squares with the arrow keys, mirrored from right to left', () => {
        const at = { cols: 3, rows: 2 };
        expect(moveInGrid(at, 'ArrowRight', false)).toEqual({ cols: 4, rows: 2 });
        expect(moveInGrid(at, 'ArrowRight', true)).toEqual({ cols: 2, rows: 2 });
        expect(moveInGrid(at, 'ArrowLeft', false)).toEqual({ cols: 2, rows: 2 });
        expect(moveInGrid(at, 'ArrowLeft', true)).toEqual({ cols: 4, rows: 2 });
        expect(moveInGrid(at, 'ArrowDown', false)).toEqual({ cols: 3, rows: 3 });
        expect(moveInGrid(at, 'ArrowUp', false)).toEqual({ cols: 3, rows: 1 });
        expect(moveInGrid(at, 'Enter', false)).toBeUndefined();
    });

    it('stops at the sides and leaves over the top and the bottom', () => {
        expect(moveInGrid(GRID, 'ArrowRight', false)).toEqual(GRID);
        expect(moveInGrid(GRID, 'ArrowDown', false)).toBe('leave');
        expect(moveInGrid({ cols: 1, rows: 1 }, 'ArrowLeft', false)).toEqual({ cols: 1, rows: 1 });
        expect(moveInGrid({ cols: 1, rows: 1 }, 'ArrowUp', false)).toBe('leave');
    });

    it('takes only a size a table can have', () => {
        expect(typedSize('12', ' 30 ')).toEqual({ cols: 12, rows: 30 });
        expect(typedSize('63', '1040')).toEqual({ cols: 63, rows: 1040 });
        for (const [cols, rows, says] of [
            ['0', '2', 'columns from 1 to 63'],
            ['64', '2', 'columns from 1 to 63'],
            ['2.5', '2', 'columns from 1 to 63'],
            ['2', '', 'rows from 1 to 32767'],
            ['2', '-3', 'rows from 1 to 32767'],
            ['63', '1041', 'up to 1040 rows'],
        ] as const) {
            const size = typedSize(cols, rows);
            expect('refusal' in size ? size.refusal : size).toContain(says);
        }
    });

    it('says columns first', () => {
        expect(sizeName({ cols: 7, rows: 4 })).toBe('7 × 4 table');
    });
});
