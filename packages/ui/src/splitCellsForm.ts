/**
 * splitCellsForm — the numbers of "Split Cells" (issue #1355). No DOM.
 */
import { tList } from '@nge/core';
import type { TableCells } from './createTableTools';
import { t } from './language';
import { LIMITS, typedSize, type TableSize } from './tableSizeModel';

const sizeOf = (c: TableCells): TableSize => ({
    cols: c.right - c.left + 1,
    rows: c.bottom - c.top + 1,
});

/** What the dialog starts with: a cell becomes two beside each other, a merged
 *  one what it covers, several cells twice as many columns, whether they are
 *  joined first or each split for itself. */
export function proposedSplit(cells: TableCells, mergeFirst: boolean): TableSize {
    const covers = sizeOf(cells);
    if (!cells.multi && covers.cols * covers.rows > 1) return covers;
    if (cells.multi && mergeFirst) {
        return { cols: Math.min(2 * covers.cols, LIMITS.cols), rows: covers.rows };
    }
    return { cols: 2, rows: 1 };
}

/** The numbers as typed, or what is wrong with them. A cell over several rows
 *  shares these with its parts, so it can be split into a divisor of them. */
export function typedSplit(
    cells: TableCells,
    mergeFirst: boolean,
    cols: string,
    rows: string,
): TableSize | { readonly refusal: string } {
    const size = typedSize(cols, rows);
    if ('refusal' in size) return size;
    /* Each for itself: the engine knows which of them are merged. */
    const over = cells.multi && !mergeFirst ? 1 : sizeOf(cells).rows;
    if (over === 1 || over % size.rows === 0) return size;
    const numbers = Array.from({ length: over }, (_, i) => i + 1).filter((n) => over % n === 0);
    return {
        refusal: t('Possible numbers of rows for this cell: {numbers}.', {
            numbers: tList(numbers.map(String)),
        }),
    };
}
