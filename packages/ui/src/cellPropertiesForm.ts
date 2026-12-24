/**
 * cellPropertiesForm - what the Cell Properties dialog holds while it is
 * open, and what Apply sends (issue #978). No DOM, so both are unit-tested;
 * `CellPropertiesDialog.tsx` is the box.
 *
 * The form is filled once per opening. Every reply of the engine carries the
 * caret's cell again, the replies to the dialog's own commands too: a form
 * that followed them went back to the old borders after the first command of
 * an Apply, and the commands after it sent those.
 */
import { createComputed, createSignal, on, type Accessor } from 'solid-js';
import type { BridgeCellBorders, BridgeCellProperties, Color } from '@nge/core';
import { fromHex, toHex } from './pagePalette';

const NO_BORDERS: BridgeCellBorders = {
    top: undefined,
    right: undefined,
    bottom: undefined,
    left: undefined,
};

/** Issue #1116 - the engine's `left` is a cell's leading edge, the right one in
 *  a right-to-left table; the form speaks of the edges one sees. Its own
 *  inverse. */
const asSeen = (edges: BridgeCellBorders, rtl: boolean): BridgeCellBorders =>
    rtl ? { ...edges, left: edges.right, right: edges.left } : edges;

/** A cell by its place in the table's grid (issue #484). */
export interface GridCell {
    row: number;
    col: number;
}

/** One command of an Apply. */
export type CellEdit = GridCell & ({ shading: Color | undefined } | { borders: BridgeCellBorders });

export interface CellPropertiesForm {
    /** The colour as it is typed; empty is no shading. */
    shading: Accessor<string>;
    /** As one sees them: `left` is on the left of the page. */
    borders: Accessor<BridgeCellBorders>;
    setShading(hex: string): void;
    setBorders(next: BridgeCellBorders): void;
    /** All commands of one Apply for `cells`, or why there are none. */
    edits(cells: readonly GridCell[]): CellEdit[] | { error: string };
}

/** `shown` is the caret's cell as the engine last reported it. */
export function createCellPropertiesForm(
    open: Accessor<boolean>,
    shown: Accessor<BridgeCellProperties | undefined>,
): CellPropertiesForm {
    const [shading, setShading] = createSignal('');
    const [borders, setBorders] = createSignal<BridgeCellBorders>(NO_BORDERS);
    /* Issue #864 - what the user touched: on several cells an untouched half
       stays every cell's own (they may differ). */
    let touched = { shading: false, borders: false };
    let opened = { shading: '', borders: '' };
    let rtl = false;

    createComputed(
        on(open, (isOpen) => {
            if (!isOpen) return;
            const cell = shown();
            const hex = cell?.shading ? toHex(cell.shading) : '';
            rtl = cell?.table_bidi_visual === true;
            const edges = asSeen(cell?.borders ?? NO_BORDERS, rtl);
            setShading(hex);
            setBorders(edges);
            opened = { shading: hex, borders: JSON.stringify(edges) };
            touched = { shading: false, borders: false };
        }),
    );

    return {
        shading,
        borders,
        setShading(hex) {
            touched.shading = true;
            setShading(hex);
        },
        setBorders(next) {
            touched.borders = true;
            setBorders(next);
        },
        edits(cells) {
            const hex = shading().trim();
            const color = hex === '' ? undefined : fromHex(hex);
            if (hex !== '' && color === undefined) {
                return { error: `Invalid shading hex: "${hex}". Use #RRGGBB or RRGGBB.` };
            }
            const edges = borders();
            /* Issue #642 - on ONE cell a value left as it opened is not sent:
               the border editor does not model every attribute a `.docx`
               stroke carries, so sending it again is not a no-op. */
            const many = cells.length > 1;
            const fill =
                touched.shading && (many || hex.toLowerCase() !== opened.shading.toLowerCase());
            const lines = touched.borders && (many || JSON.stringify(edges) !== opened.borders);
            return cells.flatMap(({ row, col }) => [
                ...(fill ? [{ row, col, shading: color }] : []),
                ...(lines ? [{ row, col, borders: asSeen(edges, rtl) }] : []),
            ]);
        },
    };
}
