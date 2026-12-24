/**
 * CellPropertiesDialog — the fill and the lines of the selected cells: a
 * colour or "No Color" (issue #955), and per line a style, width and colour in
 * the shared `BorderEditor`, the two lines across a cell with them (#1067).
 *
 * It opens with what the engine read (`GET_TABLE_PROPERTIES`) and Apply sends
 * ONE command, so one undo step; what it holds and sends is the pure
 * `cellPropertiesForm.ts`. Its openers name the gated command
 * (`protectionGate`).
 */
import { createComputed, createSignal, Show, type Component } from 'solid-js';
import { createEditorCommands, type TablePropertiesReport } from '@nge/core';
import { BorderEditor } from './BorderEditor';
import { cellPatch, openCellForm, type CellPropertiesForm } from './cellPropertiesForm';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { t, tn } from './language';

export interface CellPropertiesDialogProps {
    /** The table as the engine read it when the dialog was opened;
     *  `undefined` = closed. */
    table: TablePropertiesReport | undefined;
    onClose: () => void;
}

/** Which cells the dialog is about. */
function described(at: TablePropertiesReport): string {
    const cells = (at.to_row - at.from_row + 1) * (at.to_col - at.from_col + 1);
    return cells > 1
        ? tn(cells, '1 cell selected', '{n} cells selected')
        : t('Row {row}, Column {column}', { row: at.from_row + 1, column: at.from_col + 1 });
}

export const CellPropertiesDialog: Component<CellPropertiesDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const [form, setForm] = createSignal<CellPropertiesForm>();
    const [error, setError] = createSignal<string>();
    let opened: CellPropertiesForm | undefined;

    /* Not an effect: the boxes have to be there when the dialog looks for
       the first of them to focus. */
    createComputed(() => {
        opened = props.table && openCellForm(props.table);
        setForm(opened);
        setError(undefined);
    });

    const set = (change: Partial<CellPropertiesForm>) =>
        setForm((f) => (f ? { ...f, ...change } : f));

    const apply = async () => {
        const [table, f] = [props.table, form()];
        if (!table || !f || !opened) return;
        const answer = cellPatch(opened, f, table);
        if ('error' in answer) {
            setError(answer.error);
            return;
        }
        if (answer.patch) {
            const evt = await cmd.setTableProperties(table.table_path, answer.patch);
            if (evt.type === 'ERROR') {
                setError(refusalText(evt));
                return;
            }
        }
        props.onClose();
    };

    return (
        <Dialog
            open={props.table !== undefined}
            title={t('Cell Properties')}
            description={props.table && described(props.table)}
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
                        {t('Apply')}
                    </button>
                </>
            }
        >
            <Show when={form()}>
                {(f) => (
                    <form class="nge-form" onSubmit={(e) => e.preventDefault()}>
                        <div class="nge-form__row">
                            <label class="nge-form__label" for="nge-cell-shading">
                                {t('Shading')}
                            </label>
                            <div class="nge-form__inline">
                                <input
                                    id="nge-cell-shading-picker"
                                    class="nge-form__input nge-form__input--color"
                                    type="color"
                                    value={f().shading || '#ffffff'}
                                    onInput={(e) => set({ shading: e.currentTarget.value })}
                                    aria-label={t('Shading colour picker')}
                                />
                                <input
                                    id="nge-cell-shading"
                                    class="nge-form__input"
                                    type="text"
                                    dir="ltr"
                                    placeholder={
                                        f().shading === undefined ? t('Different colours') : '#RRGGBB'
                                    }
                                    value={f().shading ?? ''}
                                    onInput={(e) => set({ shading: e.currentTarget.value })}
                                />
                                <button
                                    class="nge-btn nge-btn--sm"
                                    type="button"
                                    aria-pressed={f().shading === ''}
                                    title={t('Take the fill away, also one the table style gives')}
                                    onClick={() => set({ shading: '' })}
                                >
                                    {t('No Color')}
                                </button>
                            </div>
                        </div>

                        <div class="nge-form__row nge-form__row--block">
                            <span class="nge-form__label">{t('Borders')}</span>
                            <BorderEditor
                                value={f().borders}
                                onChange={(borders) => set({ borders })}
                                idPrefix="nge-cell"
                            />
                        </div>

                        <Show when={error()}>
                            <div
                                class="nge-form__hint"
                                role="alert"
                                style={{ color: 'var(--nge-color-danger)' }}
                            >
                                {error()}
                            </div>
                        </Show>
                    </form>
                )}
            </Show>
        </Dialog>
    );
};
