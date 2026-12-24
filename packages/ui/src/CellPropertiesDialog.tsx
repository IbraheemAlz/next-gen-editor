/**
 * CellPropertiesDialog — modal editor for a table cell's shading +
 * per-edge borders.
 *
 * Inputs:
 *   - Background colour (hex picker + text input). Empty / blank clears
 *     shading.
 *   - Per-edge borders via the shared `BorderEditor` (issue #45): each of
 *     top/right/bottom/left holds an independent style/width/colour.
 *
 * What Apply sends is ONE `SetTableProperties` patch for the selected cells
 * (`cellPropertiesForm.ts`), so one Ctrl+Z takes it back (issue #1023).
 * `row` / `col` and the selected rectangle are GRID coordinates (#484).
 *
 * Driven by an externally-controlled `open` signal so the
 * TableContextMenu can pop it.
 */
import { createSignal, createEffect, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type BlockPath } from '@nge/core';
import { Dialog } from './Dialog';
import { BorderEditor } from './BorderEditor';
import { createCellPropertiesForm, type CellRange } from './cellPropertiesForm';
import { refusalText } from './ErrorToast';
import { t, tn } from './language';

export interface CellPropertiesDialogProps {
    open: boolean;
    onClose: () => void;
    tablePath: BlockPath | undefined;
    row: number;
    col: number;
}

export const CellPropertiesDialog: Component<CellPropertiesDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const form = createCellPropertiesForm(() => props.open, state.cellProperties);
    const [error, setError] = createSignal<string | null>(null);
    createEffect(() => {
        if (props.open) setError(null);
    });

    /* The cells the edit targets: the full rectangle when a multi-cell
       table selection is active, else just the context-menu cell. */
    const targetCells = (): CellRange => {
        const kind = state.selectionKind();
        const { row, col } = props;
        if (kind?.kind !== 'TABLE_CELLS') {
            return { from_row: row, from_col: col, to_row: row, to_col: col };
        }
        return {
            from_row: Math.min(kind.from_row, kind.to_row),
            from_col: Math.min(kind.from_col, kind.to_col),
            to_row: Math.max(kind.from_row, kind.to_row),
            to_col: Math.max(kind.from_col, kind.to_col),
        };
    };

    const apply = async () => {
        const path = props.tablePath;
        if (!path) {
            setError(t('No table cell selected.'));
            return;
        }
        const answer = form.patch(targetCells());
        if ('error' in answer) {
            setError(answer.error);
            return;
        }
        try {
            if (answer.patch) {
                const evt = await cmd.setTableProperties(path, { cells: answer.patch });
                if (evt.type === 'ERROR') {
                    setError(refusalText(evt));
                    return;
                }
            }
            props.onClose();
        } catch (e) {
            setError(String(e));
        }
    };

    const cellCount = () => {
        const { from_row, from_col, to_row, to_col } = targetCells();
        return (to_row - from_row + 1) * (to_col - from_col + 1);
    };

    return (
        <Dialog
            open={props.open}
            title={t('Cell Properties')}
            description={
                props.tablePath
                    ? cellCount() > 1
                        ? tn(cellCount(), '1 cell selected', '{n} cells selected')
                        : t('Row {row}, Column {column}', {
                              row: props.row + 1,
                              column: props.col + 1,
                          })
                    : undefined
            }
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
                            value={form.shading() || '#ffffff'}
                            onInput={(e) => form.setShading(e.currentTarget.value)}
                            aria-label={t('Shading colour picker')}
                        />
                        <input
                            id="nge-cell-shading"
                            class="nge-form__input"
                            type="text"
                            dir="ltr"
                            placeholder={t('#RRGGBB or blank to clear')}
                            value={form.shading()}
                            onInput={(e) => form.setShading(e.currentTarget.value)}
                        />
                    </div>
                </div>

                <div class="nge-form__row nge-form__row--block">
                    <span class="nge-form__label">{t('Borders')}</span>
                    <BorderEditor
                        value={form.borders()}
                        onChange={form.setBorders}
                        idPrefix="nge-cell"
                    />
                </div>

                {error() && (
                    <div class="nge-form__hint" role="alert" style={{ color: 'var(--nge-color-danger)' }}>
                        {error()}
                    </div>
                )}
            </form>
        </Dialog>
    );
};
