/**
 * TableContextMenu — what the page's menu (`PageMenu`) offers while the
 * selection is in a `<w:tbl>`, and the dialogs its rows open.
 *
 * Driven entirely by engine-reported state, never by re-parsing the
 * caret path (issues #484 / #175):
 *   - SelectionKind = `{ kind: "TABLE_CELLS", table_path, from_row,
 *     from_col, to_row, to_col }` → multi-cell selection. Merge is
 *     enabled; the row / column actions act on the rectangle's edges.
 *   - otherwise `cellProperties().address` — the caret's cell in the
 *     INNERMOST table (any depth) → single-cell caret. Single-cell
 *     operations enabled; Merge disabled.
 *   - Otherwise → not inside a table; none of these rows.
 *
 * Every column is a GRID column (what the table commands take): a merged
 * cell is a region, so "Insert column right" goes after its LAST grid
 * column (before its first one in a right-to-left table) and "Insert row
 * below" after the last row of its vertical merge.
 * "Split cell" is enabled only on a merged cell (issue #642).
 */
import { createSignal, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type TablePropertiesReport,
} from '@nge/core';
import { CellPropertiesDialog } from './CellPropertiesDialog';
import { createTableTools, type TableCells } from './createTableTools';
import { t } from './language';
import type { MenuRow } from './MenuRow';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { SortDialog } from './SortDialog';
import type { SortTarget } from './sortForm';
import { TablePropertiesDialog } from './TablePropertiesDialog';

export function createTableMenu() {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Cell-properties dialog state. Captures the table context at
     * the moment the user clicks "Cell Properties…" so the menu
     * dismissal doesn't drop the selection mid-flight. */
    const [propsOpen, setPropsOpen] = createSignal(false);
    const [propsCtx, setPropsCtx] = createSignal<TableCells | undefined>(undefined);
    /* Issue #864 — the table tools, shared with "Table layout". */
    const tools = createTableTools(cmd, state);
    const [tableProps, setTableProps] = createSignal<TablePropertiesReport>();
    const [sorting, setSorting] = createSignal<SortTarget>();

    const ctx = tools.cells;

    /* Issue #449 - every table edit is refused by every protection mode
     * (tables are not tracked changes, forms or comments), so all these
     * rows lock with the reason instead of toasting per click. */
    const gate = protectionGate(
        state,
        'insertRow',
        'insertColumn',
        'deleteTableSelection',
        'mergeCells',
        'splitCell',
        'setTableBidiVisual',
        'deleteTable',
        'setTableProperties',
        'distributeTable',
        'sortTable',
    );
    const locked = () => gate.refusal()?.title;

    const openCellProperties = () => {
        const c = ctx();
        if (!c) return;
        setPropsCtx(c);
        setPropsOpen(true);
    };
    /* Issue #79 — `<w:bidiVisual>`: the engine reports the caret
     * table's state on every `SelectionChanged` (`cell_properties.
     * table_bidi_visual`), so the checkbox reflects the live document
     * and the reply to the toggle updates it — no local optimistic copy. */
    const isRtlTable = () => state.cellProperties()?.table_bidi_visual === true;
    const toggleRtlTable = async () => {
        const c = ctx();
        if (c) await cmd.setTableBidiVisual(c.tablePath, !isRtlTable());
    };
    const table = () => state.tableProperties();
    const openWith = async (show: (t: TablePropertiesReport | undefined) => void) =>
        show(await tools.read());

    const groups: readonly (readonly MenuRow[])[] = [
        [
            { label: 'Insert row above', icon: 'row-above', why: locked, run: () => tools.insertRow('Before') },
            { label: 'Insert row below', icon: 'row-below', why: locked, run: () => tools.insertRow('After') },
            { label: 'Delete row', danger: true, why: locked, run: tools.deleteRow },
        ],
        [
            { label: 'Insert column left', icon: 'column-left', why: locked, run: () => tools.insertColumn('Left') },
            { label: 'Insert column right', icon: 'column-right', why: locked, run: () => tools.insertColumn('Right') },
            {
                label: 'Delete column',
                danger: true,
                why: () => locked() ?? untrackedReason(state),
                run: tools.deleteColumn,
            },
        ],
        [
            {
                label: 'Merge cells',
                icon: 'merge-cells',
                hint: 'Merge the selected cells',
                why: () =>
                    locked() ??
                    (tools.canMerge() ? undefined : t('Select several cells to merge')),
                run: tools.merge,
            },
            {
                label: 'Split cell',
                icon: 'split-cell',
                hint: 'Split the merged cell',
                why: () =>
                    locked() ??
                    (tools.canSplit() ? undefined : t('Only a merged cell can be split')),
                run: tools.split,
            },
            { label: 'Cell Properties…', why: locked, run: openCellProperties },
        ],
        [
            {
                label: 'Repeat header rows',
                hint: 'Repeat the rows up to this one at the top of every page',
                on: () => table()?.header === true,
                why: locked,
                run: tools.toggleHeaderRows,
            },
            { label: 'Distribute rows', why: locked, run: () => tools.distribute('Rows') },
            { label: 'Distribute columns', why: locked, run: () => tools.distribute('Columns') },
            {
                label: 'Sort…',
                icon: 'sort',
                why: () =>
                    locked() ??
                    (table()?.sortable === false
                        ? t('A table with cells merged across rows cannot be sorted')
                        : untrackedReason(state)),
                run: () => openWith((of) => setSorting(of && { of: 'rows', table: of })),
            },
            { label: 'Table Properties…', why: locked, run: () => openWith(setTableProps) },
            {
                label: 'Right-to-left table',
                hint: 'Right-to-left table: the first column is shown on the right',
                on: isRtlTable,
                why: locked,
                run: toggleRtlTable,
            },
            { label: 'Delete table', danger: true, why: locked, run: tools.deleteTable },
        ],
    ];

    /* Outside the menu, so they survive its immediate close-on-click. */
    const Dialogs: Component = () => (
        <>
        <CellPropertiesDialog
            open={propsOpen()}
            onClose={() => setPropsOpen(false)}
            tablePath={propsCtx()?.tablePath}
            row={propsCtx()?.top ?? 0}
            col={propsCtx()?.left ?? 0}
        />
        <TablePropertiesDialog table={tableProps()} onClose={() => setTableProps(undefined)} />
        <SortDialog target={sorting()} onClose={() => setSorting(undefined)} />
        </>
    );

    return { inTable: () => ctx() !== undefined, read: tools.read, groups, Dialogs };
}
