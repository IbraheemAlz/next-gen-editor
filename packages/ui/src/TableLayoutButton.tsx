/**
 * TableLayoutButton — issue #864: "Table layout": repeat header rows, row
 * breaks, distribute, AutoFit, the nine-button cell alignment, Sort, Convert
 * to Text (issue #920) and Table Properties, for the table the selection is in.
 * `TableCellButtons` — issue #863: rows and columns in and out, merge, split.
 */
import { createEffect, createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type Alignment,
    type CellVerticalAlignment,
    type TablePropertiesReport,
} from '@nge/core';
import { TableToTextDialog } from './ConvertTableDialogs';
import { createMenu } from './createMenu';
import { createTableTools } from './createTableTools';
import { Chevron, Icon, Tick, type IconName } from './icons';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { SortDialog } from './SortDialog';
import type { SortTarget } from './sortForm';
import { TablePropertiesDialog } from './TablePropertiesDialog';
import './TableLayoutButton.css';

const VERTICAL: CellVerticalAlignment[] = ['Top', 'Center', 'Bottom'];
const HORIZONTAL: Alignment[] = ['Start', 'Center', 'End'];
const ALIGNMENTS = VERTICAL.flatMap((v) => HORIZONTAL.map((h) => ({ v, h })));

export const TableLayoutButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const menu = createMenu();
    const [properties, setProperties] = createSignal<TablePropertiesReport>();
    const [sorting, setSorting] = createSignal<SortTarget>();
    const [converting, setConverting] = createSignal(false);

    /* Issue #449 — the protection modes refuse every table edit. */
    const gate = protectionGate(
        state,
        'setTableProperties',
        'distributeTable',
        'autoFitTable',
        'sortTable',
        'convertTableToText',
    );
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
                aria-label="Table layout"
                disabled={!tools.inTable() || gate.locked()}
                title={gate.title(
                    tools.inTable()
                        ? 'Header rows, sizes, alignment and sorting'
                        : 'Table layout: place the cursor in a table first',
                )}
                {...menu.trigger}
            >
                <Icon name="table-layout" />
                <span class="nge-btn__word">Table Layout</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <li role="none" class="nge-tlayout__align">
                        <span class="nge-tlayout__group" aria-hidden="true">
                            Align
                        </span>
                        <span class="nge-tlayout__grid" role="group" aria-label="Cell alignment">
                            <For each={ALIGNMENTS}>
                                {(a) => (
                                    <button
                                        class="nge-tlayout__cell"
                                        type="button"
                                        role="menuitemradio"
                                        aria-label={`Align ${a.v} ${a.h}`}
                                        title={`Align ${a.v} ${a.h}`}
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
                        label="Repeat Header Rows"
                        title="Repeat the rows up to this one at the top of every page"
                        on={table()?.header === true}
                        onPick={() => run(tools.toggleHeaderRows)}
                    />
                    <Check
                        label="Allow Row to Break Across Pages"
                        title="Let a row that does not fit continue on the next page"
                        on={table()?.allow_break === true}
                        onPick={() => run(tools.toggleAllowBreak)}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <Item
                        label="Distribute Rows"
                        disabled={(table()?.row_count ?? 0) < 2}
                        title="Make the selected rows (or all of them) equally high"
                        onPick={() => run(() => tools.distribute('Rows'))}
                    />
                    <Item
                        label="Distribute Columns"
                        disabled={(table()?.column_count ?? 0) < 2}
                        title="Make the selected columns (or all of them) equally wide"
                        onPick={() => run(() => tools.distribute('Columns'))}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <Item
                        label="AutoFit Contents"
                        onPick={() => run(() => tools.autoFit('Contents'))}
                    />
                    <Item label="AutoFit Window" onPick={() => run(() => tools.autoFit('Window'))} />
                    <Item
                        label="Fixed Column Width"
                        onPick={() => run(() => tools.autoFit('Fixed'))}
                    />
                    <li role="separator" class="nge-menu__separator" />
                    <Item
                        label="Sort…"
                        disabled={
                            table()?.sortable === false ||
                            (table()?.row_count ?? 0) < 2 ||
                            untrackedReason(state) !== undefined
                        }
                        title={
                            table()?.sortable === false
                                ? 'A table with cells merged across rows cannot be sorted'
                                : (untrackedReason(state) ?? 'Sort the rows')
                        }
                        onPick={() =>
                            void openWith((t) => setSorting(t && { of: 'rows', table: t }))
                        }
                    />
                    <Item
                        label="Convert to Text…"
                        disabled={untrackedReason(state) !== undefined}
                        title={
                            untrackedReason(state) ??
                            'Turn the selected rows, or the whole table, into text'
                        }
                        onPick={() => {
                            menu.close({ restoreFocus: false });
                            setConverting(true);
                        }}
                    />
                    <Item label="Table Properties…" onPick={() => void openWith(setProperties)} />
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
    /* Issue #449 — the protection modes refuse every table edit. */
    const gate = protectionGate(
        state,
        'insertRow',
        'insertColumn',
        'deleteTableSelection',
        'deleteTable',
        'mergeCells',
        'splitCell',
    );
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
        onPick: () => Promise<void>;
    }> = (p) => (
        <button
            class="nge-btn"
            type="button"
            aria-label={p.label}
            title={gate.title(p.title ?? p.label)}
            disabled={!tools.inTable() || gate.locked() || p.disabled === true}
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
                label="Insert row above"
                word="Above"
                icon="row-above"
                onPick={() => tools.insertRow('Before')}
            />
            <Button
                label="Insert row below"
                word="Below"
                icon="row-below"
                onPick={() => tools.insertRow('After')}
            />
            <Button
                label="Insert column left"
                word="Left"
                icon="column-left"
                onPick={() => tools.insertColumn('Left')}
            />
            <Button
                label="Insert column right"
                word="Right"
                icon="column-right"
                onPick={() => tools.insertColumn('Right')}
            />
            <div class="nge-menu-button">
                <button
                    class="nge-btn"
                    type="button"
                    title={gate.title('Delete the row, the column or the table')}
                    disabled={!tools.inTable() || gate.locked()}
                    {...menu.trigger}
                >
                    <Icon name="delete-cells" />
                    <span class="nge-btn__word">Delete</span>
                    <Chevron />
                </button>
                <Show when={menu.open()}>
                    <ul class="nge-menu" {...menu.list}>
                        <Delete label="Delete row" onPick={tools.deleteRow} />
                        <Delete
                            label="Delete column"
                            closed={untrackedReason(state)}
                            onPick={tools.deleteColumn}
                        />
                        <Delete label="Delete table" onPick={tools.deleteTable} />
                    </ul>
                </Show>
            </div>
            <Button
                label="Merge cells"
                word="Merge Cells"
                title={tools.canMerge() ? 'Merge the selected cells' : 'Select several cells to merge'}
                icon="merge-cells"
                disabled={!tools.canMerge()}
                onPick={tools.merge}
            />
            <Button
                label="Split cell"
                word="Split Cell"
                title={tools.canSplit() ? 'Split the merged cell' : 'Only a merged cell can be split'}
                icon="split-cell"
                disabled={!tools.canSplit()}
                onPick={tools.split}
            />
        </>
    );
};
