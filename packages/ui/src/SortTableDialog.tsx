/**
 * SortTableDialog — issue #864: Word's Sort for the rows of a table, by one
 * to three columns read as text, numbers or dates.
 *
 * It sorts the selected rows, or all of them from a single cell; rows that
 * repeat as header rows stay where they are whatever the box says (the
 * engine sees to it). Its openers name the gated command.
 */
import { createEffect, createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    type TablePropertiesReport,
    type TableSortKey,
    type TableSortKind,
} from '@nge/core';
import { distributed } from './createTableTools';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import './TablePropertiesDialog.css';

export interface SortTableDialogProps {
    /** The table when the dialog was opened; `undefined` = closed. */
    table: TablePropertiesReport | undefined;
    onClose: () => void;
}

const LINES = ['Sort by', 'Then by', 'Then by'];
const NONE = -1;

interface Line {
    column: number;
    kind: TableSortKind;
    descending: boolean;
}

export const SortTableDialog: Component<SortTableDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const [lines, setLines] = createSignal<Line[]>([]);
    const [header, setHeader] = createSignal(false);
    const [error, setError] = createSignal<string>();

    createEffect(() => {
        const t = props.table;
        if (!t) return;
        setLines(
            LINES.map((_, i) => ({
                column: i === 0 ? t.from_col : NONE,
                kind: 'Text' as const,
                descending: false,
            })),
        );
        /* A first row that repeats, or that the table's style draws as a
         * heading ("Table Grid" draws none), is a heading. */
        const styled = t.style_id !== undefined && t.style_id !== 'TableGrid';
        setHeader(t.header_rows > 0 || (styled && t.style_options.header_row === true));
        setError(undefined);
    });

    const set = (line: number, change: Partial<Line>) =>
        setLines((all) => all.map((l, i) => (i === line ? { ...l, ...change } : l)));

    const apply = async () => {
        const t = props.table;
        if (!t) return;
        const [from, to] = distributed('Rows', t);
        const keys: TableSortKey[] = lines().filter((l) => l.column !== NONE);
        /* A heading only exists where the first row is part of the sort. */
        const evt = await cmd.sortTable(t.table_path, from, to, keys, header() && from === 0);
        if (evt.type === 'ERROR') setError(refusalText(evt));
        else props.onClose();
    };

    return (
        <Dialog
            open={props.table !== undefined}
            title="Sort"
            onClose={props.onClose}
            size="md"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        Cancel
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="button"
                        onClick={() => void apply()}
                    >
                        OK
                    </button>
                </>
            }
        >
            <div class="nge-form">
                <For each={LINES}>
                    {(label, i) => (
                        <fieldset class="nge-tprops__section">
                            <legend class="nge-form__label">{label}</legend>
                            <span class="nge-form__inline">
                                <select
                                    class="nge-form__select"
                                    aria-label={`${label} column${i() > 1 ? ' 2' : ''}`}
                                    value={String(lines()[i()]?.column ?? NONE)}
                                    onChange={(e) =>
                                        set(i(), { column: Number(e.currentTarget.value) })
                                    }
                                >
                                    <Show when={i() > 0}>
                                        <option value={String(NONE)}>(none)</option>
                                    </Show>
                                    <For each={[...Array(props.table?.column_count ?? 0).keys()]}>
                                        {(c) => <option value={String(c)}>Column {c + 1}</option>}
                                    </For>
                                </select>
                                <select
                                    class="nge-form__select"
                                    aria-label={`${label} type${i() > 1 ? ' 2' : ''}`}
                                    value={lines()[i()]?.kind ?? 'Text'}
                                    disabled={lines()[i()]?.column === NONE}
                                    onChange={(e) =>
                                        set(i(), { kind: e.currentTarget.value as TableSortKind })
                                    }
                                >
                                    <option value="Text">Text</option>
                                    <option value="Number">Number</option>
                                    <option value="Date">Date</option>
                                </select>
                                <select
                                    class="nge-form__select"
                                    aria-label={`${label} order${i() > 1 ? ' 2' : ''}`}
                                    value={lines()[i()]?.descending ? 'desc' : 'asc'}
                                    disabled={lines()[i()]?.column === NONE}
                                    onChange={(e) =>
                                        set(i(), { descending: e.currentTarget.value === 'desc' })
                                    }
                                >
                                    <option value="asc">Ascending</option>
                                    <option value="desc">Descending</option>
                                </select>
                            </span>
                        </fieldset>
                    )}
                </For>
                <label class="nge-form__inline">
                    <input
                        type="checkbox"
                        checked={header()}
                        onChange={(e) => setHeader(e.currentTarget.checked)}
                    />
                    My list has a header row
                </label>
                <Show when={error()}>
                    <div class="nge-tprops__error" role="alert">
                        {error()}
                    </div>
                </Show>
            </div>
        </Dialog>
    );
};
