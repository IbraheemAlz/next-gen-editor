/**
 * TableContextMenu — floating menu that appears when the user
 * right-clicks (or invokes the "table actions" floater) inside a
 * `<w:tbl>`.
 *
 * Driven entirely by engine-reported state, never by re-parsing the
 * caret path (issues #484 / #175):
 *   - SelectionKind = `{ kind: "TABLE_CELLS", table_path, from_row,
 *     from_col, to_row, to_col }` → multi-cell selection. Merge is
 *     enabled; the row / column actions act on the rectangle's edges.
 *   - otherwise `cellProperties().address` — the caret's cell in the
 *     INNERMOST table (any depth) → single-cell caret. Single-cell
 *     operations enabled; Merge disabled.
 *   - Otherwise → not inside a table; the menu is suppressed.
 *
 * Every column is a GRID column (what the table commands take): a merged
 * cell is a region, so "Insert column right" goes after its LAST grid
 * column and "Insert row below" after the last row of its vertical merge.
 * "Split cell" is enabled only on a merged cell (issue #642).
 *
 * The component owns no pointer wiring of its own beyond a `contextmenu`
 * listener installed on a `target` ref (defaults to `document`). Hosts
 * that want menu-on-click (e.g., a floating "Table" affordance) supply
 * their own trigger via `triggerRef` + `open()` imperative handle.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BlockPath,
    type TablePropertiesReport,
} from '@nge/core';
import { CellPropertiesDialog } from './CellPropertiesDialog';
import { createTableTools } from './createTableTools';
import { protectionGate } from './protectionGate';
import { SortTableDialog } from './SortTableDialog';
import { TablePropertiesDialog } from './TablePropertiesDialog';
import './TableContextMenu.css';

/** What the menu acts on: a table (at any depth) and a rectangle of its
 *  logical GRID — the caret cell's region or the selected cells. */
interface TableContext {
    tablePath: BlockPath;
    top: number;
    left: number;
    bottom: number;
    right: number;
    /** A multi-cell (TABLE_CELLS) selection — Merge is enabled. */
    multi: boolean;
}

export interface TableContextMenuProps {
    /** Element to install the contextmenu listener on. Defaults to
     *  document.body so right-click anywhere inside the canvas surface
     *  triggers the menu when the caret is inside a table. */
    target?: HTMLElement | (() => HTMLElement | undefined);
}

export const TableContextMenu: Component<TableContextMenuProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [open, setOpen] = createSignal(false);
    const [pos, setPos] = createSignal<{ x: number; y: number }>({ x: 0, y: 0 });
    /* Cell-properties dialog state. Captures the table context at
     * the moment the user clicks "Cell Properties…" so the menu
     * dismissal doesn't drop the selection mid-flight. */
    const [propsOpen, setPropsOpen] = createSignal(false);
    const [propsCtx, setPropsCtx] = createSignal<TableContext | undefined>(undefined);
    /* Issue #864 — the table tools, shared with "Table layout". */
    const tools = createTableTools(cmd, state);
    const [tableProps, setTableProps] = createSignal<TablePropertiesReport>();
    const [sorting, setSorting] = createSignal<TablePropertiesReport>();
    let menuEl: HTMLUListElement | undefined;

    const ctx = createMemo<TableContext | undefined>(() => {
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

    /* Issue #449 - every table edit is refused by every protection mode
     * (tables are not tracked changes, forms or comments), so the whole
     * menu locks with the reason instead of toasting per click. */
    const gate = protectionGate(
        state,
        'insertRow',
        'insertColumn',
        'deleteRow',
        'deleteColumn',
        'mergeCells',
        'splitCell',
        'setTableBidiVisual',
        'deleteTable',
        'setCellShading',
        'setCellBorders',
        'setTableProperties',
        'distributeTable',
        'sortTable',
    );

    const close = () => setOpen(false);
    const isInTable = () => ctx() !== undefined;
    const isMultiCell = () => ctx()?.multi === true;
    /* Issue #642 — only a merged cell (a grid region wider or taller than
     * one position) has anything to split; the engine answers any other
     * split as a no-op, so the item says so instead of doing nothing. */
    const canSplit = () => {
        const c = ctx();
        return c !== undefined && !c.multi && (c.bottom > c.top || c.right > c.left);
    };

    /* Listen for contextmenu on the target; suppress browser menu only
     * when we're actually inside a table — otherwise the user keeps the
     * native right-click. */
    createEffect(() => {
        const t =
            typeof props.target === 'function'
                ? props.target() ?? document.body
                : props.target ?? document.body;

        const onContext = (e: MouseEvent) => {
            if (!isInTable()) return;
            e.preventDefault();
            setPos({ x: e.clientX, y: e.clientY });
            setOpen(true);
            void tools.read();
            /* Keep the whole menu on the screen. */
            const box = menuEl?.getBoundingClientRect();
            if (!box) return;
            setPos({
                x: Math.max(0, Math.min(e.clientX, window.innerWidth - box.width)),
                y: Math.max(0, Math.min(e.clientY, window.innerHeight - box.height)),
            });
        };
        const onAwayClick = (e: MouseEvent) => {
            if (!open()) return;
            const root = e.target as HTMLElement | null;
            if (root && root.closest('.nge-tcm')) return;
            close();
        };
        const onEsc = (e: KeyboardEvent) => {
            if (e.key === 'Escape') close();
        };

        t.addEventListener('contextmenu', onContext);
        window.addEventListener('mousedown', onAwayClick);
        window.addEventListener('keydown', onEsc);
        onCleanup(() => {
            t.removeEventListener('contextmenu', onContext);
            window.removeEventListener('mousedown', onAwayClick);
            window.removeEventListener('keydown', onEsc);
        });
    });

    /* Sprint 2 hotfix: insert-side is named explicitly so the bridge
     * never has to interpret `row - 1` math. `Before(row=0)` is the
     * canonical "insert above row 0" anchor — no underflow. */
    const insertAbove = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.insertRow(c.tablePath, c.top, 'Before');
        close();
    };
    const insertBelow = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.insertRow(c.tablePath, c.bottom, 'After');
        close();
    };
    const insertLeft = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.insertColumn(c.tablePath, c.left, 'Before');
        close();
    };
    const insertRight = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.insertColumn(c.tablePath, c.right, 'After');
        close();
    };
    const deleteRowFn = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.deleteRow(c.tablePath, c.top);
        close();
    };
    const deleteColumnFn = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.deleteColumn(c.tablePath, c.left);
        close();
    };
    const mergeSelected = async () => {
        const c = ctx();
        if (!c?.multi) return;
        await cmd.mergeCells(c.tablePath, c.top, c.left, c.bottom, c.right);
        close();
    };
    const splitCellFn = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.splitCell(c.tablePath, c.top, c.left);
        close();
    };
    const openCellProperties = () => {
        const c = ctx();
        if (!c) return;
        setPropsCtx(c);
        setPropsOpen(true);
        close();
    };
    /* Issue #79 — `<w:bidiVisual>`: the engine reports the caret
     * table's state on every `SelectionChanged` (`cell_properties.
     * table_bidi_visual`), so the checkbox reflects the live document
     * and the reply to the toggle updates it — no local optimistic copy. */
    const isRtlTable = () => state.cellProperties()?.table_bidi_visual === true;
    const toggleRtlTable = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.setTableBidiVisual(c.tablePath, !isRtlTable());
        close();
    };
    const table = () => state.tableProperties();
    const run = (action: () => Promise<void>) => {
        close();
        void action();
    };
    const openWith = async (show: (t: TablePropertiesReport | undefined) => void) => {
        close();
        show(await tools.read());
    };
    const deleteTableFn = async () => {
        const c = ctx();
        if (!c) return;
        await cmd.deleteTable(c.tablePath);
        close();
    };

    return (
        <>
        <Show when={open() && isInTable()}>
            <ul
                ref={menuEl}
                class="nge-tcm"
                role="menu"
                aria-label="Table actions"
                style={{
                    left: `${pos().x}px`,
                    top: `${pos().y}px`,
                }}
            >
                <li role="presentation" class="nge-tcm__group">Rows</li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void insertAbove()}>
                        Insert row above
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void insertBelow()}>
                        Insert row below
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item nge-tcm__item--danger" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void deleteRowFn()}>
                        Delete row
                    </button>
                </li>

                <li role="presentation" class="nge-tcm__separator" />
                <li role="presentation" class="nge-tcm__group">Columns</li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void insertLeft()}>
                        Insert column left
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void insertRight()}>
                        Insert column right
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item nge-tcm__item--danger" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void deleteColumnFn()}>
                        Delete column
                    </button>
                </li>

                <li role="presentation" class="nge-tcm__separator" />
                <li role="presentation" class="nge-tcm__group">Cells</li>
                <li role="none">
                    <button
                        class="nge-tcm__item"
                        type="button"
                        role="menuitem"
                        disabled={!isMultiCell() || gate.locked()}
                        title={
                            gate.refusal()?.title ??
                            (isMultiCell() ? 'Merge selected cells' : 'Select multiple cells to merge')
                        }
                        onClick={() => void mergeSelected()}
                    >
                        Merge cells
                    </button>
                </li>
                <li role="none">
                    <button
                        class="nge-tcm__item"
                        type="button"
                        role="menuitem"
                        disabled={!canSplit() || gate.locked()}
                        title={
                            gate.refusal()?.title ??
                            (canSplit() ? 'Split the merged cell' : 'Only a merged cell can be split')
                        }
                        onClick={() => void splitCellFn()}
                    >
                        Split cell
                    </button>
                </li>

                <li role="presentation" class="nge-tcm__separator" />
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={openCellProperties}>
                        Cell Properties…
                    </button>
                </li>
                <li role="presentation" class="nge-tcm__separator" />
                <li role="presentation" class="nge-tcm__group">Table</li>
                <li role="none">
                    <button
                        class="nge-tcm__item nge-tcm__item--check"
                        type="button"
                        role="menuitemcheckbox"
                        aria-checked={table()?.header === true}
                        disabled={gate.locked()}
                        title={gate.title('Repeat the rows up to this one at the top of every page')}
                        onClick={() => run(tools.toggleHeaderRows)}
                    >
                        <span class="nge-tcm__check" aria-hidden="true">
                            {table()?.header === true ? '✓' : ''}
                        </span>
                        Repeat header rows
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.distribute('Rows'))}>
                        Distribute rows
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.distribute('Columns'))}>
                        Distribute columns
                    </button>
                </li>
                <li role="none">
                    <button
                        class="nge-tcm__item"
                        type="button"
                        role="menuitem"
                        disabled={gate.locked() || table()?.sortable === false}
                        title={
                            gate.refusal()?.title ??
                            (table()?.sortable === false
                                ? 'A table with cells merged across rows cannot be sorted'
                                : undefined)
                        }
                        onClick={() => void openWith(setSorting)}
                    >
                        Sort…
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void openWith(setTableProps)}>
                        Table Properties…
                    </button>
                </li>
                <li role="none">
                    <button
                        class="nge-tcm__item nge-tcm__item--check"
                        classList={{ 'nge-tcm__item--checked': isRtlTable() }}
                        type="button"
                        role="menuitemcheckbox"
                        aria-checked={isRtlTable()}
                        disabled={gate.locked()}
                        title={gate.title('Right-to-left table: the first column is shown on the right')}
                        onClick={() => void toggleRtlTable()}
                    >
                        <span class="nge-tcm__check" aria-hidden="true">
                            {isRtlTable() ? '✓' : ''}
                        </span>
                        Right-to-left table
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item nge-tcm__item--danger" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void deleteTableFn()}>
                        Delete table
                    </button>
                </li>
            </ul>
        </Show>
        {/* Dialog lives outside the menu Show so it survives the
            menu's immediate close-on-click. */}
        <CellPropertiesDialog
            open={propsOpen()}
            onClose={() => setPropsOpen(false)}
            tablePath={propsCtx()?.tablePath}
            row={propsCtx()?.top ?? 0}
            col={propsCtx()?.left ?? 0}
        />
        <TablePropertiesDialog table={tableProps()} onClose={() => setTableProps(undefined)} />
        <SortTableDialog table={sorting()} onClose={() => setSorting(undefined)} />
        </>
    );
};
