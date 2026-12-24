/**
 * createTableTools — issue #864: what the Table tab and the table context
 * menu do to the table the selection is in. The engine says which rows and
 * columns are selected (`GET_TABLE_PROPERTIES`), asked right before each
 * action, so a click just made counts; the shell re-derives nothing.
 */
import { createMemo } from 'solid-js';
import type {
    Alignment,
    BlockPath,
    CellTextDirection,
    CellVerticalAlignment,
    EditorCommands,
    EditorState,
    InsertSide,
    TableAutoFit,
    TableAxis,
    TableCellsPatch,
    TablePropertiesReport,
} from '@nge/core';

/**
 * A rectangle of a table's logical GRID, at any depth: the selected cells, or
 * the caret's cell with everything it spans (issues #484 / #175).
 */
export interface TableCells {
    tablePath: BlockPath;
    top: number;
    left: number;
    bottom: number;
    right: number;
    /** Several cells are selected, not one with the caret in it. */
    multi: boolean;
}

type CellLook = Omit<TableCellsPatch, 'from_row' | 'from_col' | 'to_row' | 'to_col'>;

export interface TableTools {
    /** Is the selection in a table? */
    inTable: () => boolean;
    /** The cells the row, column and cell commands act on. */
    cells: () => TableCells | undefined;
    /** A new row / column at the edge of `cells()`: a merged cell is a region,
     *  so "below" is under the last row it spans. */
    insertRow: (side: InsertSide) => Promise<void>;
    /** On the side the user SEES: a right-to-left table begins at the right. */
    insertColumn: (side: 'Left' | 'Right') => Promise<void>;
    /** Every row / column the selection touches (issue #1064). */
    deleteRow: () => Promise<void>;
    deleteColumn: () => Promise<void>;
    deleteTable: () => Promise<void>;
    canMerge: () => boolean;
    merge: () => Promise<void>;
    /** Only a merged cell has anything to split (issue #642). */
    canSplit: () => boolean;
    split: () => Promise<void>;
    /** Ask the engine about the table; `undefined` outside one. */
    read: () => Promise<TablePropertiesReport | undefined>;
    distribute: (axis: TableAxis) => Promise<void>;
    autoFit: (mode: TableAutoFit) => Promise<void>;
    align: (vertical: CellVerticalAlignment, horizontal: Alignment) => Promise<void>;
    /** The way the text of the selected cells runs (issue #1061). */
    turnText: (direction: CellTextDirection) => Promise<void>;
    /** Repeat the rows down to the selected ones as header rows, or stop. */
    toggleHeaderRows: () => Promise<void>;
    toggleAllowBreak: () => Promise<void>;
}

/** The selected rows / columns when there are several, else all of them. */
export function distributed(axis: TableAxis, t: TablePropertiesReport): [number, number] {
    const [from, to, count] =
        axis === 'Rows'
            ? [t.from_row, t.to_row, t.row_count]
            : [t.from_col, t.to_col, t.column_count];
    return to > from ? [from, to] : [0, count - 1];
}

/** The rows "Repeat header rows" acts on: a header row above a row that is
 *  none repeats nothing in Word, so the block always starts at the top. */
export function headerRowsPatch(t: TablePropertiesReport): {
    from: number;
    to: number;
    header: boolean;
} {
    const on = t.header !== true;
    return { from: 0, to: on ? t.to_row : Math.max(t.to_row, t.header_rows - 1), header: on };
}

export function createTableTools(cmd: EditorCommands, state: EditorState): TableTools {
    const inTable = () =>
        state.selectionKind()?.kind === 'TABLE_CELLS' ||
        state.cellProperties()?.address !== undefined;
    const read = async () => {
        const evt = await cmd.getTableProperties();
        return evt.type === 'TABLE_PROPERTIES' ? evt.table : undefined;
    };
    const cells = createMemo((): TableCells | undefined => {
        const kind = state.selectionKind();
        if (kind?.kind === 'TABLE_CELLS') {
            return {
                tablePath: kind.table_path,
                top: kind.from_row,
                left: kind.from_col,
                bottom: kind.to_row,
                right: kind.to_col,
                multi: true,
            };
        }
        const at = state.cellProperties()?.address;
        if (!at) return undefined;
        return {
            tablePath: at.table_path,
            top: at.row,
            left: at.col,
            bottom: at.row + Math.max(1, at.row_span) - 1,
            right: at.col + Math.max(1, at.col_span) - 1,
            multi: false,
        };
    });
    const canMerge = () => cells()?.multi === true;
    const canSplit = () => {
        const c = cells();
        return c !== undefined && !c.multi && (c.bottom > c.top || c.right > c.left);
    };
    /** One edit of the selected cells. */
    const setCells = async (look: CellLook) => {
        const t = await read();
        if (!t) return;
        await cmd.setTableProperties(t.table_path, {
            cells: {
                from_row: t.from_row,
                from_col: t.from_col,
                to_row: t.to_row,
                to_col: t.to_col,
                ...look,
            },
        });
    };
    return {
        inTable,
        read,
        cells,
        async insertRow(side) {
            const c = cells();
            if (c) await cmd.insertRow(c.tablePath, side === 'Before' ? c.top : c.bottom, side);
        },
        async insertColumn(side) {
            const c = cells();
            if (!c) return;
            const before = (side === 'Left') !== (state.cellProperties()?.table_bidi_visual === true);
            await cmd.insertColumn(
                c.tablePath,
                before ? c.left : c.right,
                before ? 'Before' : 'After',
            );
        },
        async deleteRow() {
            if (inTable()) await cmd.deleteTableSelection('Rows');
        },
        async deleteColumn() {
            if (inTable()) await cmd.deleteTableSelection('Columns');
        },
        async deleteTable() {
            const c = cells();
            if (c) await cmd.deleteTable(c.tablePath);
        },
        canMerge,
        async merge() {
            const c = cells();
            if (c?.multi) await cmd.mergeCells(c.tablePath, c.top, c.left, c.bottom, c.right);
        },
        canSplit,
        async split() {
            const c = cells();
            if (c) await cmd.splitCell(c.tablePath, c.top, c.left);
        },
        async distribute(axis) {
            const t = await read();
            if (!t) return;
            const [from, to] = distributed(axis, t);
            await cmd.distributeTable(t.table_path, axis, from, to);
        },
        async autoFit(mode) {
            const t = await read();
            if (t) await cmd.autoFitTable(t.table_path, mode);
        },
        align: (vertical, horizontal) => setCells({ vertical, horizontal }),
        turnText: (text_direction) => setCells({ text_direction }),
        async toggleHeaderRows() {
            const t = await read();
            if (t) await cmd.setTableProperties(t.table_path, { rows: headerRowsPatch(t) });
        },
        async toggleAllowBreak() {
            const t = await read();
            if (!t) return;
            await cmd.setTableProperties(t.table_path, {
                rows: { from: t.from_row, to: t.to_row, allow_break: t.allow_break !== true },
            });
        },
    };
}
