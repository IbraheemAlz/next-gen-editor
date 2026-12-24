/* Issue #864 — the Table Properties dialog's rules: mixed opens empty, an
 * untouched field sends nothing, one OK is one patch. */
import { describe, expect, it } from 'vitest';
import type { TablePropertiesReport } from '@nge/core';
import { distributed, headerRowsPatch } from './createTableTools';
import { canRepeat, openForm, patchFrom, suggestedMeasure } from './tablePropertiesForm';

const report = (over: Partial<TablePropertiesReport> = {}): TablePropertiesReport => ({
    table_path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
    row_count: 4,
    column_count: 3,
    from_row: 1,
    from_col: 0,
    to_row: 2,
    to_col: 0,
    alignment: 'Start',
    indent_pt: 0,
    width: { kind: 'AUTO' },
    style_options: {
        header_row: true,
        total_row: false,
        banded_rows: true,
        first_column: true,
        last_column: false,
        banded_columns: false,
    },
    autofit: true,
    bidi_visual: false,
    sortable: true,
    header_rows: 0,
    header: false,
    allow_break: true,
    row_height: { kind: 'AUTO' },
    column_width: { kind: 'POINTS', points: 150.45 },
    vertical: 'Top',
    ...over,
});

describe('table properties form', () => {
    it('sends nothing for a dialog nobody touched', () => {
        const t = report();
        const form = openForm(t);
        expect(patchFrom(form, { ...form }, t)).toEqual({ patch: undefined });
    });

    it('opens a mixed value empty and leaves it alone', () => {
        const { row_height: _h, header: _x, vertical: _v, ...rest } = report();
        const t = rest as TablePropertiesReport;
        const form = openForm(t);
        expect([form.heightKind, form.height, form.header, form.vertical]).toEqual(['', '', '', '']);
        expect(patchFrom(form, { ...form, allowBreak: 'no' }, t)).toEqual({
            patch: { rows: { from: 1, to: 2, allow_break: false } },
        });
    });

    it('puts every change of one OK in one patch', () => {
        const t = report();
        const form = openForm(t);
        const answer = patchFrom(
            form,
            {
                ...form,
                alignment: 'Center',
                widthKind: 'PERCENT',
                width: '80',
                heightKind: 'EXACTLY',
                height: '20,5',
                column: '72',
                vertical: 'Center',
            },
            t,
        );
        expect(answer).toEqual({
            patch: {
                alignment: 'Center',
                width: { kind: 'PERCENT', percent: 80 },
                rows: { from: 1, to: 2, height: { kind: 'EXACTLY', points: 20.5 } },
                columns: { from: 0, to: 0, width: { kind: 'POINTS', points: 72 } },
                cells: { from_row: 1, from_col: 0, to_row: 2, to_col: 0, vertical: 'Center' },
            },
        });
    });

    it('says what is wrong with a number', () => {
        const t = report();
        const form = openForm(t);
        const answer = patchFrom(form, { ...form, widthKind: 'POINTS', width: '9000' }, t);
        expect(answer).toEqual({
            error: 'Preferred width: type a number from 0 to 1584 pt.',
        });
        for (const [raw, points] of [['2 cm', 56.69], ['1in', 72], ['25.4 mm', 72], ['36 pt', 36]] as const) {
            const typed = patchFrom(form, { ...form, widthKind: 'POINTS', width: raw }, t);
            const width = 'patch' in typed ? typed.patch?.width : undefined;
            expect(width?.kind === 'POINTS' ? width.points : NaN, raw).toBeCloseTo(points, 1);
        }
        expect(patchFrom(form, { ...form, widthKind: 'PERCENT', width: '50%' }, t)).toEqual({
            patch: { width: { kind: 'PERCENT', percent: 50 } },
        });
        expect(patchFrom(form, { ...form, widthKind: 'POINTS', width: '5 miles' }, t)).toHaveProperty(
            'error',
        );
        /* Arabic digits are digits; "1,000" was read as one point. */
        expect(patchFrom(form, { ...form, widthKind: 'POINTS', width: '١٢٫٥ pt' }, t)).toEqual({
            patch: { width: { kind: 'POINTS', points: 12.5 } },
        });
        expect(patchFrom(form, { ...form, widthKind: 'POINTS', width: '1,000' }, t)).toEqual({
            error: 'Preferred width: type a number from 0 to 1584 pt.',
        });
        expect(suggestedMeasure('POINTS', 451.303)).toBe('451.3');
        expect(suggestedMeasure('PERCENT', 451.3)).toBe('100');
    });
});

describe('the header row flag', () => {
    it('is offered where the rows above repeat too', () => {
        expect(canRepeat(report({ from_row: 0 }))).toBe(true);
        expect(canRepeat(report({ from_row: 1, header_rows: 1 }))).toBe(true);
        expect(canRepeat(report({ from_row: 2, header_rows: 1 }))).toBe(false);
    });
});

describe('table tools', () => {
    it('distributes the selection, or the whole table from one cell', () => {
        expect(distributed('Rows', report())).toEqual([1, 2]);
        expect(distributed('Columns', report())).toEqual([0, 2]);
    });

    it('repeats the rows down to the selection, and stops all of them', () => {
        expect(headerRowsPatch(report())).toEqual({ from: 0, to: 2, header: true });
        const on = report({ header: true, header_rows: 4 });
        expect(headerRowsPatch(on)).toEqual({ from: 0, to: 3, header: false });
    });
});
