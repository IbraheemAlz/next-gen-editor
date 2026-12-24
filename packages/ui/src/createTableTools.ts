/**
 * createTableTools — issue #864: what "Table layout" and the table context
 * menu do to the table the selection is in. The engine says which rows and
 * columns are selected (`GET_TABLE_PROPERTIES`), asked right before each
 * action, so a click just made counts; the shell re-derives nothing.
 */
import type {
    Alignment,
    CellVerticalAlignment,
    EditorCommands,
    EditorState,
    TableAutoFit,
    TableAxis,
    TablePropertiesReport,
} from '@nge/core';

export interface TableTools {
    /** Is the selection in a table? */
    inTable: () => boolean;
    /** Ask the engine about the table; `undefined` outside one. */
    read: () => Promise<TablePropertiesReport | undefined>;
    distribute: (axis: TableAxis) => Promise<void>;
    autoFit: (mode: TableAutoFit) => Promise<void>;
    align: (vertical: CellVerticalAlignment, horizontal: Alignment) => Promise<void>;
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
    return {
        inTable,
        read,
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
        async align(vertical, horizontal) {
            const t = await read();
            if (!t) return;
            await cmd.setTableProperties(t.table_path, {
                cells: {
                    from_row: t.from_row,
                    from_col: t.from_col,
                    to_row: t.to_row,
                    to_col: t.to_col,
                    vertical,
                    horizontal,
                },
            });
        },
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
