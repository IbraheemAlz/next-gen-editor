/* Issues #978 / #955 / #1067 - what Cell Properties and the Borders menu send. */
import { describe, expect, it } from 'vitest';
import type { BridgeBorderStroke, CellFill, TablePropertiesReport } from '@nge/core';
import {
    cellPatch,
    choicePatch,
    isChosen,
    NO_LINE,
    openCellForm,
    type CellPropertiesForm,
} from './cellPropertiesForm';

const line: BridgeBorderStroke = { style: 'Single', size_eighth_pt: 4, color: undefined };
const thick: BridgeBorderStroke = { style: 'Double', size_eighth_pt: 12, color: undefined };
const YELLOW: CellFill = { kind: 'COLOR', color: { r: 255, g: 255, b: 0, a: 255 } };
const NO_COLOR: CellFill = { kind: 'NONE' };
const CELLS = { from_row: 0, from_col: 1, to_row: 2, to_col: 1 };

type Over = { [field in keyof TablePropertiesReport]?: TablePropertiesReport[field] | undefined };

function report(over: Over = {}): TablePropertiesReport {
    const borders = { top: line, right: NO_LINE, bottom: undefined, left: line, tl2br: NO_LINE, tr2bl: NO_LINE };
    return {
        ...CELLS,
        bidi_visual: false,
        fill: NO_COLOR,
        borders,
        ...over,
    } as TablePropertiesReport;
}

function sent(t: TablePropertiesReport, change: (form: CellPropertiesForm) => CellPropertiesForm) {
    const opened = openCellForm(t);
    const answer = cellPatch(opened, change(opened), t);
    if ('error' in answer) throw new Error(answer.error);
    return answer.patch?.cells;
}

describe('Cell Properties', () => {
    it('sends nothing when nothing changed', () => {
        expect(sent(report(), (f) => f)).toBeUndefined();
        const yellow = report({ fill: YELLOW });
        expect(openCellForm(yellow).shading).toBe('#ffff00');
        expect(sent(yellow, (f) => ({ ...f, shading: 'FFFF00' }))).toBeUndefined();
        expect(sent(report({ fill: undefined }), (f) => f)).toBeUndefined();
    });

    it('sends a fill and lines together, only the changed ones', () => {
        const patch = sent(report(), (f) => ({
            shading: '#FFFF00',
            borders: { ...f.borders, bottom: thick, left: NO_LINE, tl2br: line },
        }));
        expect(patch).toEqual({
            ...CELLS,
            fill: YELLOW,
            borders: { bottom: thick, left: NO_LINE, tl2br: line },
        });
    });

    it('says "No Color" for a cell with a fill and for cells with different ones', () => {
        for (const fill of [YELLOW, undefined]) {
            const patch = sent(report({ fill }), (f) => ({ ...f, shading: '' }));
            expect(patch).toEqual({ ...CELLS, fill: NO_COLOR });
        }
        expect(sent(report(), (f) => ({ ...f, shading: '' }))).toBeUndefined();
    });

    it('says what is wrong with a colour', () => {
        const t = report();
        const form = { ...openCellForm(t), shading: 'yellow' };
        expect(cellPatch(openCellForm(t), form, t)).toEqual({
            error: 'Invalid shading hex: "yellow". Use #RRGGBB or RRGGBB.',
        });
    });

    it('means the left and right of the page in a right-to-left table', () => {
        const t = report({ bidi_visual: true });
        expect(openCellForm(t).borders.right).toEqual(line);
        const patch = sent(t, (f) => ({ ...f, borders: { ...f.borders, right: NO_LINE } }));
        expect(patch?.borders).toEqual({ left: NO_LINE });
        expect(choicePatch('left', t).cells?.borders).toEqual({ right: line });
    });
});

describe('the Borders menu', () => {
    it('shows what is on and turns it on or off', () => {
        const t = report();
        expect(['top', 'right', 'bottom', 'tl2br', 'all', 'none'].map((c) => isChosen(c as 'top', t))).toEqual([
            true,
            false,
            false,
            false,
            false,
            false,
        ]);
        expect(choicePatch('top', t)).toEqual({ cells: { ...CELLS, borders: { top: NO_LINE } } });
        expect(choicePatch('tr2bl', t).cells?.borders).toEqual({ tr2bl: line });
    });

    it('sets all four sides, and takes every line away', () => {
        const all = choicePatch('all', report()).cells?.borders;
        expect(all).toEqual({ top: line, right: line, bottom: line, left: line });
        const none = choicePatch('none', report()).cells?.borders;
        expect(Object.values(none ?? {})).toEqual(Array(6).fill(NO_LINE));
        expect(isChosen('none', report({ borders: none! }))).toBe(true);
    });
});
