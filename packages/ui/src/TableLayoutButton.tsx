/**
 * TableLayoutButton — issue #864: "Table layout": repeat header rows, row
 * breaks, distribute, AutoFit, the nine-button cell alignment, Sort, Split
 * Table (issue #1356), Convert to Text (issue #920) and Table Properties, for
 * the table the selection is in.
 * `TableCellButtons` — issue #863: rows and columns in and out, merge, split
 * (issue #1355).
 */
import { createEffect, createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withShortcut,
    type Alignment,
    type CellVerticalAlignment,
    type TablePropertiesReport,
} from '@nge/core';
import { createMenu } from './createMenu';
import { createTableTools, type TableCells } from './createTableTools';
import { Chevron, Icon, Tick, type IconName } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { SortDialog } from './SortDialog';
import type { SortTarget } from './sortForm';
import { SplitCellsDialog } from './SplitCellsDialog';
import { TablePropertiesDialog } from './TablePropertiesDialog';
import { TableToTextDialog } from './TableToTextDialog';
import './TableLayoutButton.css';

/** Three rows of three, as they stand in the menu. */
const ALIGNMENTS: readonly { v: CellVerticalAlignment; h: Alignment; label: string }[] = [
    { v: 'Top', h: 'Start', label: 'Align Top Start' },
    { v: 'Top', h: 'Center', label: 'Align Top Center' },
    { v: 'Top', h: 'End', label: 'Align Top End' },
    { v: 'Center', h: 'Start', label: 'Align Center Start' },
    { v: 'Center', h: 'Center', label: 'Align Center Center' },
    { v: 'Center', h: 'End', label: 'Align Center End' },
    { v: 'Bottom', h: 'Start', label: 'Align Bottom Start' },
    { v: 'Bottom', h: 'Center', label: 'Align Bottom Center' },
    { v: 'Bottom', h: 'End', label: 'Align Bottom End' },
];

export const TableLayoutButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const menu = createMenu();
    const [properties, setProperties] = createSignal<TablePropertiesReport>();
    const [sorting, setSorting] = createSignal<SortTarget>();
    const [converting, setConverting] = createSignal(false);

    const gate = protectionGate(
        state,
        'setTableProperties',
        'distributeTable',
        'autoFitTable',
        'sortTable',
    );
    /* Issues #1356 / #920 — nothing records a table made into two or into
       text, so a document for tracked changes takes everything here but that. */
    const unrecordedGate = protectionGate(state, 'splitTable', 'convertTableToText');
    const unrecorded = () => unrecordedGate.refusal()?.title ?? untrackedReason(state);
    const table = () => state.tableProperties();

    /* The menu shows the table's values: ask when it opens. */
    createEffect(() => {
        if (menu.open()) void tools.read();
    });
    const run = (action: () => Promise<void>) => {
        menu.close();
        void action();
    };
    const openWith = async (show: (t: TablePropertiesReport | undefined) => void) => {
        menu.close();
        show(await tools.read());
    };

    const Item: Component<{ label: string; disabled?: boolean; title?: string; onPick: () => void }> = (
        p,
    ) => (
        <li role="none">
            <button
                class="nge-menu__item"
                type="button"
                role="menuitem"
                disabled={p.disabled ?? false}
                title={p.title}
                onClick={() => p.onPick()}
            >
                <Tick on={false} />
                {p.label}
            </button>
        </li>
    );
    const Check: Component<{ label: string; title: string; on: boolean; onPick: () => void }> = (p) => (
        <li role="none">
            <button
                class="nge-menu__item"
                type="button"
                role="menuitemcheckbox"
                aria-checked={p.on}
                title={p.title}
                onClick={() => p.onPick()}
            >
                <Tick on={p.on} />
                {p.label}
            </button>
        </li>
    );

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Table layout')}
                disabled={!tools.inTable() || gate.locked()}
                title={gate.title(
                    t(tools.inTable()
                        ? 'Header rows, sizes, alignment and sorting'
                        : 'Table layout: place the cursor in a table first'),
                )}
                {...menu.trigger}
            >
                <Icon name="table-layout" />
                <span class="nge-btn__word">{t('Table Layout')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <li role="none" class="nge-tlayout__align">
                        <span class="nge-tlayout__group" aria-hidden="true">
                            {t('Align')}
                        </span>
                        {/* On the side the text goes to, whatever the interface speaks. */}
                        <span
                            class="nge-tlayout__grid"
                            dir={state.paragraphDirection() === 'Rtl' ? 'rtl' : 'ltr'}
                            role="group"
                            aria-label={t('Cell alignment')}
                        >
                            <For each={ALIGNMENTS}>
                                {(a) => (
                                    <button
                                        class="nge-tlayout__cell"
                                        type="button"
                                        role="menuitemradio"
                                        aria-label={t(a.label)}
                                        title={t(a.label)}
                                        aria-checked={
                                            table()?.vertical === a.v && table()?.horizontal === a.h
                                        }
                                        data-vertical={a.v}
                                        data-horizontal={a.h}
                                        onClick={() => run(() => tools.align(a.v, a.h))}
                                    >
                                        <span class="nge-tlayout__lines" aria-hidden="true" />
                                    </button>
                                )}
                            </For>
                        </span>
                    </li>
                    <li role="separator" class="nge-menu__separator" />
                    <Check
                        label={t('Repeat Header Rows')}
                        title={t('Repeat the rows up to this one at the top of every page')}
                        on={table()?.header === true}
                        onPick={() => run(tools.toggleHeaderRows)}
                    />
                    <Check
                        label={t('Allow Row to Break Across Pages')}
                        title={t('Let a row that does not fit continue on the next page')}
                        on={table()?.allow_break === true}
                        onPick={() => run(tools.toggleAllowBreak)}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <Item
                        label={t('Distribute Rows')}
                        disabled={(table()?.row_count ?? 0) < 2}
                        title={t('Make the selected rows (or all of them) equally high')}
                        onPick={() => run(() => tools.distribute('Rows'))}
                    />
                    <Item
                        label={t('Distribute Columns')}
                        disabled={(table()?.column_count ?? 0) < 2}
                        title={t('Make the selected columns (or all of them) equally wide')}
                        onPick={() => run(() => tools.distribute('Columns'))}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <Item
                        label={t('AutoFit Contents')}
                        onPick={() => run(() => tools.autoFit('Contents'))}
                    />
                    <Item label={t('AutoFit Window')} onPick={() => run(() => tools.autoFit('Window'))} />
                    <Item
                        label={t('Fixed Column Width')}
                        onPick={() => run(() => tools.autoFit('Fixed'))}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <Item
                        label={t('Sort…')}
                        disabled={table()?.sortable === false || (table()?.row_count ?? 0) < 2}
                        title={
                            table()?.sortable === false
                                ? t('A table with cells merged across rows cannot be sorted')
                                : t('Sort the rows')
                        }
                        onPick={() =>
                            void openWith((t) => setSorting(t && { of: 'rows', table: t }))
                        }
                    />
                    <Item
                        label={t('Split Table')}
                        disabled={unrecorded() !== undefined}
                        title={
                            unrecorded() ??
                            withShortcut(
                                t('Make a table of its own of the rows from this one on'),
                                'column-break',
                            )
                        }
                        onPick={() => run(async () => void (await cmd.splitTable()))}
                    />
                    <Item
                        label={t('Convert to Text…')}
                        disabled={unrecorded() !== undefined}
                        title={
                            unrecorded() ??
                            t('Turn the selected rows, or the whole table, into text')
                        }
                        onPick={() => {
                            menu.close({ restoreFocus: false });
                            setConverting(true);
                        }}
                    />
                    <Item label={t('Table Properties…')} onPick={() => void openWith(setProperties)} />
                </ul>
            </Show>
            <TablePropertiesDialog table={properties()} onClose={() => setProperties(undefined)} />
            <SortDialog target={sorting()} onClose={() => setSorting(undefined)} />
            <TableToTextDialog open={converting()} onClose={() => setConverting(false)} />
        </div>
    );
};

export const TableCellButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const menu = createMenu();
    const gate = protectionGate(state, 'insertRow', 'deleteTableSelection', 'deleteTable');
    /* Issue #488 — columns, merged and split cells cannot be tracked, so a
       document for tracked changes keeps them closed too. */
    const shapeGate = protectionGate(state, 'insertColumn', 'mergeCells', 'splitCells');
    const shapeClosed = () => shapeGate.refusal()?.title ?? untrackedReason(state);
    const [splitting, setSplitting] = createSignal<TableCells>();
    const run = (action: () => Promise<void>) => {
        menu.close();
        void action();
    };

    const Button: Component<{
        label: string;
        word: string;
        title?: string;
        icon: IconName;
        disabled?: boolean;
        /** Why it is closed for now. */
        closed?: string | undefined;
        onPick: () => Promise<void>;
    }> = (p) => (
        <button
            class="nge-btn"
            type="button"
            aria-label={p.label}
            title={gate.title(p.closed ?? p.title ?? p.label)}
            disabled={
                !tools.inTable() || gate.locked() || p.disabled === true || p.closed !== undefined
            }
            onClick={() => void p.onPick()}
        >
            <Icon name={p.icon} />
            <span class="nge-btn__word">{p.word}</span>
        </button>
    );
    const Delete: Component<{
        label: string;
        closed?: string | undefined;
        onPick: () => Promise<void>;
    }> = (p) => (
        <li role="none">
            <button
                class="nge-menu__item"
                type="button"
                role="menuitem"
                disabled={p.closed !== undefined}
                title={p.closed}
                onClick={() => run(p.onPick)}
            >
                {p.label}
            </button>
        </li>
    );

    return (
        <>
            <Button
                label={t('Insert row above')}
                word={t('Above')}
                icon="row-above"
                onPick={() => tools.insertRow('Before')}
            />
            <Button
                label={t('Insert row below')}
                word={t('Below')}
                icon="row-below"
                onPick={() => tools.insertRow('After')}
            />
            <Button
                label={t('Insert column left')}
                word={t('Left')}
                icon="column-left"
                closed={shapeClosed()}
                onPick={() => tools.insertColumn('Left')}
            />
            <Button
                label={t('Insert column right')}
                word={t('Right')}
                icon="column-right"
                closed={shapeClosed()}
                onPick={() => tools.insertColumn('Right')}
            />
            <div class="nge-menu-button">
                <button
                    class="nge-btn"
                    type="button"
                    title={gate.title(t('Delete the row, the column or the table'))}
                    disabled={!tools.inTable() || gate.locked()}
                    {...menu.trigger}
                >
                    <Icon name="delete-cells" />
                    <span class="nge-btn__word">{t('Delete')}</span>
                    <Chevron />
                </button>
                <Show when={menu.open()}>
                    <ul class="nge-menu" {...menu.list}>
                        <Delete label={t('Delete row')} onPick={tools.deleteRow} />
                        <Delete
                            label={t('Delete column')}
                            closed={shapeClosed()}
                            onPick={tools.deleteColumn}
                        />
                        <Delete label={t('Delete table')} onPick={tools.deleteTable} />
                    </ul>
                </Show>
            </div>
            <Button
                label={t('Merge cells')}
                word={t('Merge Cells')}
                title={t(tools.canMerge() ? 'Merge the selected cells' : 'Select several cells to merge')}
                icon="merge-cells"
                disabled={!tools.canMerge()}
                closed={shapeClosed()}
                onPick={tools.merge}
            />
            <Button
                label={t('Split cells')}
                word={t('Split Cells')}
                title={t('Split the cell, or the selected cells, into columns and rows')}
                icon="split-cell"
                closed={shapeClosed()}
                onPick={async () => {
                    setSplitting(await tools.askCells());
                }}
            />
            <SplitCellsDialog cells={splitting()} onClose={() => setSplitting(undefined)} />
        </>
    );
};
