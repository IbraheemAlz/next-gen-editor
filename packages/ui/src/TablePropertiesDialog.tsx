/**
 * TablePropertiesDialog — issue #864: Word's Table Properties for the table
 * the selection is in: Table (alignment, indent, preferred width, margins of
 * its cells), Row (height, page break, header row), Column (preferred width),
 * Cell (vertical alignment, own margins). The rules live in the pure
 * `tablePropertiesForm.ts`.
 *
 * Its openers name the gated command (`protectionGate`).
 */
import {
    createComputed,
    createEffect,
    createSignal,
    For,
    Show,
    type Component,
    type JSX,
} from 'solid-js';
import {
    createEditorCommands,
    type TableAlignment,
    type CellVerticalAlignment,
    type TablePropertiesReport,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { t } from './language';
import {
    canRepeat,
    marginSides,
    openForm,
    patchFrom,
    suggestedMeasure,
    withSameMargins,
    withTableMargin,
    type CellSide,
    type HeightKind,
    type Margins,
    type Mixed,
    type TablePropertiesForm,
    type WidthKind,
} from './tablePropertiesForm';
import './TablePropertiesDialog.css';

export interface TablePropertiesDialogProps {
    /** The table as the engine read it when the dialog was opened;
     *  `undefined` = closed. */
    table: TablePropertiesReport | undefined;
    onClose: () => void;
}

const span = (one: string, more: string, from: number, to: number) =>
    from === to ? t(one, { n: from + 1 }) : t(more, { from: from + 1, to: to + 1 });

export const TablePropertiesDialog: Component<TablePropertiesDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const [form, setForm] = createSignal<TablePropertiesForm>();
    const [error, setError] = createSignal<string>();
    let opened: TablePropertiesForm | undefined;

    /* Not an effect: the boxes have to be there when the dialog looks for
       the first of them to focus. */
    createComputed(() => {
        const t = props.table;
        opened = t && openForm(t);
        setForm(opened);
        setError(undefined);
    });

    const set = (change: Partial<TablePropertiesForm>) =>
        setForm((f) => (f ? { ...f, ...change } : f));

    const apply = async () => {
        const [t, f] = [props.table, form()];
        if (!t || !f || !opened) return;
        const answer = patchFrom(opened, f, t);
        if ('error' in answer) {
            setError(answer.error);
            return;
        }
        if (answer.patch) {
            const evt = await cmd.setTableProperties(t.table_path, answer.patch);
            if (evt.type === 'ERROR') {
                setError(refusalText(evt));
                return;
            }
        }
        props.onClose();
    };

    const NumberBox = (p: {
        label: string;
        value: string;
        unit: string;
        disabled?: boolean;
        onInput: (v: string) => void;
    }): JSX.Element => (
        <span class="nge-form__inline">
            <input
                class="nge-form__input nge-tprops__number"
                type="text"
                inputmode="decimal"
                aria-label={p.label}
                title={p.unit === 'pt' ? t('Points, or a number with cm, mm or in') : undefined}
                value={p.value}
                disabled={p.disabled ?? false}
                onInput={(e) => p.onInput(e.currentTarget.value)}
            />
            <span class="nge-form__hint">{t(p.unit)}</span>
        </span>
    );
    /** The four margins, named by the sides they are on on the page. */
    const MarginBoxes = (p: {
        label: string;
        rtl: boolean;
        values: Margins;
        disabled?: boolean;
        onInput: (side: CellSide, typed: string) => void;
    }): JSX.Element => (
        <div class="nge-tprops__margins" role="group" aria-label={p.label}>
            <For each={marginSides(p.rtl)}>
                {([side, name]) => (
                    <span class="nge-tprops__margin">
                        <span aria-hidden="true">{t(name)}</span>
                        <NumberBox
                            label={t(name)}
                            unit="pt"
                            value={p.values[side]}
                            disabled={p.disabled ?? false}
                            onInput={(typed) => p.onInput(side, typed)}
                        />
                    </span>
                )}
            </For>
        </div>
    );
    /** A flag the selected rows may not share: a third, empty state. */
    const Flag = (p: {
        label: string;
        value: Mixed<'yes' | 'no'>;
        onChange: (v: 'yes' | 'no') => void;
        /** Why the box cannot be used now. */
        refused?: string | undefined;
    }): JSX.Element => (
        <label class="nge-form__inline" title={p.refused}>
            <input
                type="checkbox"
                disabled={p.refused !== undefined}
                ref={(el) => createEffect(() => (el.indeterminate = p.value === ''))}
                checked={p.value === 'yes'}
                onChange={(e) => p.onChange(e.currentTarget.checked ? 'yes' : 'no')}
            />
            {p.label}
        </label>
    );

    return (
        <Dialog
            open={props.table !== undefined}
            title={t('Table Properties')}
            onClose={props.onClose}
            size="md"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="button"
                        onClick={() => void apply()}
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <Show when={props.table && form() ? { t: props.table, f: form()! } : undefined}>
                {(open) => (
                    <form
                        class="nge-form"
                        onSubmit={(e) => {
                            e.preventDefault();
                            void apply();
                        }}
                    >
                        <fieldset class="nge-tprops__section">
                            <legend class="nge-form__label">{t('Table')}</legend>
                            <div class="nge-form__row">
                                <span>{t('Alignment')}</span>
                                <select
                                    class="nge-form__select"
                                    aria-label={t('Table alignment')}
                                    value={open().f.alignment}
                                    onChange={(e) =>
                                        set({ alignment: e.currentTarget.value as TableAlignment })
                                    }
                                >
                                    <option value="Start">{t('Start')}</option>
                                    <option value="Center">{t('Center')}</option>
                                    <option value="End">{t('End')}</option>
                                </select>
                            </div>
                            <div class="nge-form__row">
                                <span>{t('Indent from start')}</span>
                                <NumberBox
                                    label={t('Indent from start')}
                                    unit="pt"
                                    value={open().f.indent}
                                    disabled={open().f.alignment !== 'Start'}
                                    onInput={(indent) => set({ indent })}
                                />
                            </div>
                            <div class="nge-form__row">
                                <span>{t('Preferred width')}</span>
                                <span class="nge-form__inline">
                                    <select
                                        class="nge-form__select"
                                        aria-label={t('Preferred width is in')}
                                        value={open().f.widthKind}
                                        onChange={(e) => {
                                            const widthKind = e.currentTarget.value as WidthKind;
                                            set({
                                                widthKind,
                                                width: suggestedMeasure(
                                                    widthKind,
                                                    open().t.width_shown_pt,
                                                ),
                                            });
                                        }}
                                    >
                                        <option value="AUTO">{t('Automatic')}</option>
                                        <option value="POINTS">{t('Points')}</option>
                                        <option value="PERCENT">{t('Percent')}</option>
                                    </select>
                                    <NumberBox
                                        label={t('Preferred width')}
                                        unit={open().f.widthKind === 'PERCENT' ? '%' : 'pt'}
                                        value={open().f.width}
                                        disabled={open().f.widthKind === 'AUTO'}
                                        onInput={(width) => set({ width })}
                                    />
                                </span>
                            </div>
                            <div>{t('Default cell margins')}</div>
                            <MarginBoxes
                                label={t('Default cell margins')}
                                rtl={open().t.bidi_visual}
                                values={open().f.margins}
                                onInput={(side, typed) =>
                                    set(withTableMargin(open().f, side, typed))
                                }
                            />
                        </fieldset>
                        <fieldset class="nge-tprops__section">
                            <legend class="nge-form__label">
                                {span(
                                    'Row {n}',
                                    'Rows {from}–{to}',
                                    open().t.from_row,
                                    open().t.to_row,
                                )}
                            </legend>
                            <div class="nge-form__row">
                                <span>{t('Height')}</span>
                                <span class="nge-form__inline">
                                    <select
                                        class="nge-form__select"
                                        aria-label={t('Row height is')}
                                        value={open().f.heightKind}
                                        onChange={(e) => {
                                            const heightKind = e.currentTarget.value as HeightKind;
                                            set({
                                                heightKind,
                                                height: suggestedMeasure(
                                                    heightKind,
                                                    open().t.row_height_shown_pt,
                                                ),
                                            });
                                        }}
                                    >
                                        <Show when={open().f.heightKind === ''}>
                                            <option value="" />
                                        </Show>
                                        <option value="AUTO">{t('Automatic')}</option>
                                        <option value="AT_LEAST">{t('At least')}</option>
                                        <option value="EXACTLY">{t('Exactly')}</option>
                                    </select>
                                    <NumberBox
                                        label={t('Row height')}
                                        unit="pt"
                                        value={open().f.height}
                                        disabled={['', 'AUTO'].includes(open().f.heightKind)}
                                        onInput={(height) => set({ height })}
                                    />
                                </span>
                            </div>
                            <Flag
                                label={t('Allow row to break across pages')}
                                value={open().f.allowBreak}
                                onChange={(allowBreak) => set({ allowBreak })}
                            />
                            <Flag
                                label={t('Repeat as header row at the top of each page')}
                                value={open().f.header}
                                onChange={(header) => set({ header })}
                                refused={
                                    canRepeat(open().t)
                                        ? undefined
                                        : t(
                                              'Only rows at the top of a table repeat: select them from the first row on',
                                          )
                                }
                            />
                        </fieldset>
                        <fieldset class="nge-tprops__section">
                            <legend class="nge-form__label">
                                {span(
                                    'Column {n}',
                                    'Columns {from}–{to}',
                                    open().t.from_col,
                                    open().t.to_col,
                                )}
                            </legend>
                            <div class="nge-form__row">
                                <span>{t('Preferred width')}</span>
                                <span class="nge-form__inline">
                                    <select
                                        class="nge-form__select"
                                        aria-label={t('Column width is in')}
                                        value={open().f.columnKind}
                                        onChange={(e) => {
                                            const columnKind = e.currentTarget.value as WidthKind;
                                            set({
                                                columnKind,
                                                column: suggestedMeasure(
                                                    columnKind,
                                                    open().t.column_width_shown_pt,
                                                ),
                                            });
                                        }}
                                    >
                                        <Show when={open().f.columnKind === ''}>
                                            <option value="" />
                                        </Show>
                                        <option value="AUTO">{t('Automatic')}</option>
                                        <option value="POINTS">{t('Points')}</option>
                                        <option value="PERCENT">{t('Percent')}</option>
                                    </select>
                                    <NumberBox
                                        label={t('Column width')}
                                        unit={open().f.columnKind === 'PERCENT' ? '%' : 'pt'}
                                        value={open().f.column}
                                        disabled={['', 'AUTO'].includes(open().f.columnKind)}
                                        onInput={(column) => set({ column })}
                                    />
                                </span>
                            </div>
                        </fieldset>
                        <fieldset class="nge-tprops__section">
                            <legend class="nge-form__label">{t('Cell')}</legend>
                            <div class="nge-form__row">
                                <span>{t('Vertical alignment')}</span>
                                <select
                                    class="nge-form__select"
                                    aria-label={t('Vertical alignment')}
                                    value={open().f.vertical}
                                    onChange={(e) =>
                                        set({
                                            vertical: e.currentTarget
                                                .value as Mixed<CellVerticalAlignment>,
                                        })
                                    }
                                >
                                    <Show when={open().f.vertical === ''}>
                                        <option value="" />
                                    </Show>
                                    <option value="Top">{t('Top')}</option>
                                    <option value="Center">{t('Center')}</option>
                                    <option value="Bottom">{t('Bottom')}</option>
                                </select>
                            </div>
                            <Flag
                                label={t('Same margins as the whole table')}
                                value={open().f.sameMargins}
                                onChange={(same) => set(withSameMargins(open().f, same))}
                            />
                            <MarginBoxes
                                label={t('Cell margins')}
                                rtl={open().t.bidi_visual}
                                values={open().f.cellMargins}
                                disabled={open().f.sameMargins === 'yes'}
                                onInput={(side, typed) =>
                                    set({
                                        cellMargins: { ...open().f.cellMargins, [side]: typed },
                                    })
                                }
                            />
                        </fieldset>
                        <Show when={error()}>
                            <div class="nge-tprops__error" role="alert">
                                {error()}
                            </div>
                        </Show>
                        {/* Enter in a box is OK. */}
                        <button type="submit" hidden aria-hidden="true" tabIndex={-1} />
                    </form>
                )}
            </Show>
        </Dialog>
    );
};
