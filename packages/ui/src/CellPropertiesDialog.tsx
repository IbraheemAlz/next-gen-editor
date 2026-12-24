/**
 * CellPropertiesDialog — modal editor for a table cell's shading +
 * per-edge borders.
 *
 * Inputs:
 *   - Background colour (hex picker + text input). Empty / blank clears
 *     shading (`setCellShading` with `undefined`).
 *   - Per-edge borders via the shared `BorderEditor` (issue #45): each of
 *     top/right/bottom/left holds an independent style/width/colour.
 *
 * When the current selection spans multiple cells
 * (`selectionKind() === 'TABLE_CELLS'`) the borders + shading apply to
 * every cell in the rectangle (a client-side loop — the engine's
 * `SetCellBorders` is single-cell, one undo push per cell). What is sent is
 * settled before the first command goes out: `cellPropertiesForm.ts`
 * (issue #978). Issue #484 —
 * `row` / `col` and the rectangle are GRID coordinates, which the
 * commands take (a merged cell receives the same values once per grid
 * position it covers).
 *
 * Driven by an externally-controlled `open` signal so the
 * TableContextMenu can pop it.
 */
import { createSignal, createEffect, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type BlockPath } from '@nge/core';
import { Dialog } from './Dialog';
import { BorderEditor } from './BorderEditor';
import { createCellPropertiesForm, type GridCell } from './cellPropertiesForm';
import { refusalText } from './ErrorToast';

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
    const targetCells = (): GridCell[] => {
        const kind = state.selectionKind();
        if (kind && kind.kind === 'TABLE_CELLS') {
            const cells: GridCell[] = [];
            const r0 = Math.min(kind.from_row, kind.to_row);
            const r1 = Math.max(kind.from_row, kind.to_row);
            const c0 = Math.min(kind.from_col, kind.to_col);
            const c1 = Math.max(kind.from_col, kind.to_col);
            for (let r = r0; r <= r1; r++)
                for (let c = c0; c <= c1; c++) cells.push({ row: r, col: c });
            return cells;
        }
        return [{ row: props.row, col: props.col }];
    };

    const apply = async () => {
        const path = props.tablePath;
        if (!path) {
            setError('No table cell selected.');
            return;
        }
        const edits = form.edits(targetCells());
        if ('error' in edits) {
            setError(edits.error);
            return;
        }
        try {
            for (const edit of edits) {
                const evt =
                    'borders' in edit
                        ? await cmd.setCellBorders(path, edit.row, edit.col, edit.borders)
                        : await cmd.setCellShading(path, edit.row, edit.col, edit.shading);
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

    const cellCount = () => targetCells().length;

    return (
        <Dialog
            open={props.open}
            title="Cell Properties"
            description={
                props.tablePath
                    ? cellCount() > 1
                        ? `${cellCount()} cells selected`
                        : `Row ${props.row + 1}, Column ${props.col + 1}`
                    : undefined
            }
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
                        Apply
                    </button>
                </>
            }
        >
            <form class="nge-form" onSubmit={(e) => e.preventDefault()}>
                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-cell-shading">
                        Shading
                    </label>
                    <div class="nge-form__inline">
                        <input
                            id="nge-cell-shading-picker"
                            class="nge-form__input nge-form__input--color"
                            type="color"
                            value={form.shading() || '#ffffff'}
                            onInput={(e) => form.setShading(e.currentTarget.value)}
                            aria-label="Shading colour picker"
                        />
                        <input
                            id="nge-cell-shading"
                            class="nge-form__input"
                            type="text"
                            dir="ltr"
                            placeholder="#RRGGBB or blank to clear"
                            value={form.shading()}
                            onInput={(e) => form.setShading(e.currentTarget.value)}
                        />
                    </div>
                </div>

                <div class="nge-form__row nge-form__row--block">
                    <span class="nge-form__label">Borders</span>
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
