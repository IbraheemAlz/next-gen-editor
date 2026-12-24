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
 * column (before its first one in a right-to-left table) and "Insert row
 * below" after the last row of its vertical merge.
 * "Split cell" is enabled only on a merged cell (issue #642).
 *
 * The component owns no pointer wiring of its own beyond a `contextmenu`
 * listener installed on a `target` ref (defaults to `document`). Hosts
 * that want menu-on-click (e.g., a floating "Table" affordance) supply
 * their own trigger via `triggerRef` + `open()` imperative handle.
 */
import {
    createEffect,
    createSignal,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type TablePropertiesReport,
} from '@nge/core';
import { CellPropertiesDialog } from './CellPropertiesDialog';
import { createTableTools, type TableCells } from './createTableTools';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { SortDialog } from './SortDialog';
import type { SortTarget } from './sortForm';
import { TablePropertiesDialog } from './TablePropertiesDialog';
import './TableContextMenu.css';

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
    const [propsCtx, setPropsCtx] = createSignal<TableCells | undefined>(undefined);
    /* Issue #864 — the table tools, shared with "Table layout". */
    const tools = createTableTools(cmd, state);
    const [tableProps, setTableProps] = createSignal<TablePropertiesReport>();
    const [sorting, setSorting] = createSignal<SortTarget>();
    let menuEl: HTMLUListElement | undefined;

    const ctx = tools.cells;

    /* Issue #449 - every table edit is refused by every protection mode
     * (tables are not tracked changes, forms or comments), so the whole
     * menu locks with the reason instead of toasting per click. */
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

    const close = () => setOpen(false);
    const isInTable = () => ctx() !== undefined;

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

    return (
        <>
        <Show when={open() && isInTable()}>
            <ul
                ref={menuEl}
                class="nge-tcm"
                role="menu"
                aria-label={t('Table actions')}
                style={{
                    left: `${pos().x}px`,
                    top: `${pos().y}px`,
                }}
            >
                <li role="presentation" class="nge-tcm__group">{t('Rows')}</li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.insertRow('Before'))}>
                        {t('Insert row above')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.insertRow('After'))}>
                        {t('Insert row below')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item nge-tcm__item--danger" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(tools.deleteRow)}>
                        {t('Delete row')}
                    </button>
                </li>

                <li role="presentation" class="nge-tcm__separator" />
                <li role="presentation" class="nge-tcm__group">{t('Columns')}</li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.insertColumn('Left'))}>
                        {t('Insert column left')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.insertColumn('Right'))}>
                        {t('Insert column right')}
                    </button>
                </li>
                <li role="none">
                    <button
                        class="nge-tcm__item nge-tcm__item--danger"
                        type="button"
                        role="menuitem"
                        disabled={gate.locked() || untrackedReason(state) !== undefined}
                        title={gate.refusal()?.title ?? untrackedReason(state)}
                        onClick={() => run(tools.deleteColumn)}
                    >
                        {t('Delete column')}
                    </button>
                </li>

                <li role="presentation" class="nge-tcm__separator" />
                <li role="presentation" class="nge-tcm__group">{t('Cells')}</li>
                <li role="none">
                    <button
                        class="nge-tcm__item"
                        type="button"
                        role="menuitem"
                        disabled={!tools.canMerge() || gate.locked()}
                        title={
                            gate.refusal()?.title ??
                            (tools.canMerge() ? t('Merge selected cells') : t('Select multiple cells to merge'))
                        }
                        onClick={() => run(tools.merge)}
                    >
                        {t('Merge cells')}
                    </button>
                </li>
                <li role="none">
                    <button
                        class="nge-tcm__item"
                        type="button"
                        role="menuitem"
                        disabled={!tools.canSplit() || gate.locked()}
                        title={
                            gate.refusal()?.title ??
                            (tools.canSplit() ? t('Split the merged cell') : t('Only a merged cell can be split'))
                        }
                        onClick={() => run(tools.split)}
                    >
                        {t('Split cell')}
                    </button>
                </li>

                <li role="presentation" class="nge-tcm__separator" />
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={openCellProperties}>
                        {t('Cell Properties…')}
                    </button>
                </li>
                <li role="presentation" class="nge-tcm__separator" />
                <li role="presentation" class="nge-tcm__group">{t('Table')}</li>
                <li role="none">
                    <button
                        class="nge-tcm__item nge-tcm__item--check"
                        type="button"
                        role="menuitemcheckbox"
                        aria-checked={table()?.header === true}
                        disabled={gate.locked()}
                        title={gate.title(t('Repeat the rows up to this one at the top of every page'))}
                        onClick={() => run(tools.toggleHeaderRows)}
                    >
                        <span class="nge-tcm__check" aria-hidden="true">
                            {table()?.header === true ? '✓' : ''}
                        </span>
                        {t('Repeat header rows')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.distribute('Rows'))}>
                        {t('Distribute rows')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(() => tools.distribute('Columns'))}>
                        {t('Distribute columns')}
                    </button>
                </li>
                <li role="none">
                    <button
                        class="nge-tcm__item"
                        type="button"
                        role="menuitem"
                        disabled={
                            gate.locked() ||
                            table()?.sortable === false ||
                            untrackedReason(state) !== undefined
                        }
                        title={
                            gate.refusal()?.title ??
                            (table()?.sortable === false
                                ? t('A table with cells merged across rows cannot be sorted')
                                : untrackedReason(state))
                        }
                        onClick={() =>
                            void openWith((t) => setSorting(t && { of: 'rows', table: t }))
                        }
                    >
                        {t('Sort…')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => void openWith(setTableProps)}>
                        {t('Table Properties…')}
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
                        title={gate.title(t('Right-to-left table: the first column is shown on the right'))}
                        onClick={() => void toggleRtlTable()}
                    >
                        <span class="nge-tcm__check" aria-hidden="true">
                            {isRtlTable() ? '✓' : ''}
                        </span>
                        {t('Right-to-left table')}
                    </button>
                </li>
                <li role="none">
                    <button class="nge-tcm__item nge-tcm__item--danger" type="button" role="menuitem" disabled={gate.locked()} title={gate.refusal()?.title} onClick={() => run(tools.deleteTable)}>
                        {t('Delete table')}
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
        <SortDialog target={sorting()} onClose={() => setSorting(undefined)} />
        </>
    );
};
