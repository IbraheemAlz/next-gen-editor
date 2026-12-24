/**
 * TableLayoutButton — issue #864: "Table layout": repeat header rows, row
 * breaks, distribute, AutoFit, the nine-button cell alignment, Sort and
 * Table Properties, for the table the selection is in.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type Alignment,
    type CellVerticalAlignment,
    type TablePropertiesReport,
} from '@nge/core';
import { createMenu } from './createMenu';
import { createTableTools } from './createTableTools';
import { protectionGate } from './protectionGate';
import { SortTableDialog } from './SortTableDialog';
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
    const [sorting, setSorting] = createSignal<TablePropertiesReport>();

    /* Issue #449 — the protection modes refuse every table edit. */
    const gate = protectionGate(
        state,
        'setTableProperties',
        'distributeTable',
        'autoFitTable',
        'sortTable',
    );
    const table = () => state.tableProperties();

    /** The menu shows the table's values, so it opens once they are read. */
    const toggle = async () => {
        if (!menu.open()) await tools.read();
        menu.toggle();
    };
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
                class="nge-tlayout__item"
                type="button"
                role="menuitem"
                disabled={p.disabled ?? false}
                title={p.title}
                onClick={() => p.onPick()}
            >
                {p.label}
            </button>
        </li>
    );
    const Check: Component<{ label: string; title: string; on: boolean; onPick: () => void }> = (p) => (
        <li role="none">
            <button
                class="nge-tlayout__item"
                type="button"
                role="menuitemcheckbox"
                aria-checked={p.on}
                title={p.title}
                onClick={() => p.onPick()}
            >
                <span class="nge-tlayout__check" aria-hidden="true">
                    {p.on ? '✓' : ''}
                </span>
                {p.label}
            </button>
        </li>
    );

    return (
        <div class="nge-tlayout">
            <button
                class="nge-btn"
                type="button"
                disabled={!tools.inTable() || gate.locked()}
                title={gate.title(
                    tools.inTable()
                        ? 'Header rows, sizes, alignment and sorting'
                        : 'Table layout: place the cursor in a table first',
                )}
                {...menu.trigger}
                onClick={() => void toggle()}
            >
                Table layout
            </button>
            <Show when={menu.open()}>
                <ul class="nge-tlayout__menu" {...menu.list}>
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
                    <li role="separator" class="nge-tlayout__separator" />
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
                    <li role="separator" class="nge-tlayout__separator" />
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
                    <li role="separator" class="nge-tlayout__separator" />
                    <Item
                        label="AutoFit Contents"
                        onPick={() => run(() => tools.autoFit('Contents'))}
                    />
                    <Item label="AutoFit Window" onPick={() => run(() => tools.autoFit('Window'))} />
                    <Item
                        label="Fixed Column Width"
                        onPick={() => run(() => tools.autoFit('Fixed'))}
                    />
                    <li role="separator" class="nge-tlayout__separator" />
                    <Item
                        label="Sort…"
                        disabled={table()?.sortable === false || (table()?.row_count ?? 0) < 2}
                        title={
                            table()?.sortable === false
                                ? 'A table with cells merged across rows cannot be sorted'
                                : 'Sort the rows'
                        }
                        onPick={() => void openWith(setSorting)}
                    />
                    <Item label="Table Properties…" onPick={() => void openWith(setProperties)} />
                </ul>
            </Show>
            <TablePropertiesDialog table={properties()} onClose={() => setProperties(undefined)} />
            <SortTableDialog table={sorting()} onClose={() => setSorting(undefined)} />
        </div>
    );
};
