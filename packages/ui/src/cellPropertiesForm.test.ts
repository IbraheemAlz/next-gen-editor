/* Issue #978 - what the Cell Properties dialog sends. */
import { createRoot, createSignal } from 'solid-js';
import { describe, expect, it } from 'vitest';
import type { BridgeCellBorders, BridgeCellProperties } from '@nge/core';
import { createCellPropertiesForm, type CellRange } from './cellPropertiesForm';

const NONE: BridgeCellBorders = {
    top: undefined,
    right: undefined,
    bottom: undefined,
    left: undefined,
};
const line = { style: 'Single', size_eighth_pt: 4, color: undefined } as const;
const ALL: BridgeCellBorders = { top: line, right: line, bottom: line, left: line };
const YELLOW = { r: 255, g: 255, b: 0, a: 255 };

/** The open dialog over a cell; `reply` is any answer of the engine: it
 *  carries the caret's cell again, as a new object. */
function opened(cell: Partial<BridgeCellProperties> = {}) {
    const report = (): BridgeCellProperties => ({
        shading: undefined,
        borders: { ...NONE },
        table_bidi_visual: false,
        ...cell,
    });
    const [open, setOpen] = createSignal(false);
    const [shown, setShown] = createSignal<BridgeCellProperties | undefined>(report());
    const form = createRoot(() => createCellPropertiesForm(open, shown));
    setOpen(true);
    return {
        form,
        reply: () => setShown(report()),
        reopen: () => {
            setOpen(false);
            setOpen(true);
        },
    };
}

/** What Apply sends. */
function applied({ form }: ReturnType<typeof opened>, cells: CellRange) {
    const answer = form.patch(cells);
    if ('error' in answer) throw new Error(answer.error);
    return answer.patch;
}

const ONE: CellRange = { from_row: 0, from_col: 0, to_row: 0, to_col: 0 };
const TWO: CellRange = { ...ONE, to_row: 1 };

describe('Cell Properties', () => {
    it('gives every selected cell the chosen borders', () => {
        const dialog = opened();
        dialog.form.setBorders(ALL);
        expect(applied(dialog, TWO)).toEqual({ ...TWO, borders: ALL });
    });

    it('applies a fill and borders together', () => {
        const dialog = opened();
        dialog.form.setShading('#FFFF00');
        dialog.form.setBorders(ALL);
        const fill = { kind: 'COLOR', color: YELLOW };
        expect(applied(dialog, ONE)).toEqual({ ...ONE, fill, borders: ALL });
    });

    it('keeps what the user typed when an answer of the engine arrives', () => {
        const dialog = opened();
        dialog.form.setShading('#FF');
        dialog.form.setBorders(ALL);
        dialog.reply();
        expect(dialog.form.shading()).toBe('#FF');
        expect(dialog.form.borders()).toEqual(ALL);
        dialog.reopen();
        expect(dialog.form.shading()).toBe('');
        expect(dialog.form.borders()).toEqual(NONE);
    });

    it('sends only what the user changed', () => {
        const dialog = opened({ shading: YELLOW, borders: ALL });
        expect(dialog.form.shading()).toBe('#ffff00');
        expect(applied(dialog, TWO)).toBeUndefined();
        /* The value it has already: nothing for one cell, for several cells
           the others may differ. */
        dialog.form.setShading('FFFF00');
        expect(applied(dialog, TWO)).toEqual({ ...TWO, fill: { kind: 'COLOR', color: YELLOW } });
        dialog.form.setShading('#FFFF00');
        expect(applied(dialog, ONE)).toBeUndefined();
        dialog.form.setShading('');
        expect(applied(dialog, ONE)).toEqual({ ...ONE, fill: { kind: 'NONE' } });
    });

    it('speaks of the edges one sees in a right-to-left table (#1116)', () => {
        const leading = { ...NONE, left: line };
        const dialog = opened({ table_bidi_visual: true, borders: leading });
        expect(dialog.form.borders()).toEqual({ ...NONE, right: line });
        dialog.form.setBorders({ ...NONE, left: line });
        expect(applied(dialog, ONE)).toEqual({ ...ONE, borders: { ...NONE, right: line } });
        /* Back to what the cell has: nothing to send. */
        dialog.form.setBorders({ ...NONE, right: line });
        expect(applied(dialog, ONE)).toBeUndefined();
    });

    it('says what is wrong with a colour', () => {
        const { form } = opened();
        form.setShading('yellow');
        expect(form.patch(ONE)).toEqual({
            error: 'Invalid shading hex: "yellow". Use #RRGGBB or RRGGBB.',
        });
    });
});
