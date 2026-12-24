/**
 * InsertTableDialog — Insert > Table > "Choose columns and rows…" (issue
 * #1049): a table larger than the grid of squares. The engine knows the
 * limits; its refusal is shown here.
 */
import { createEffect, createSignal, Show, type Component } from 'solid-js';
import { createEditorCommands } from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { NumberField } from './NumberField';
import './TablePropertiesDialog.css';

export interface InsertTableDialogProps {
    open: boolean;
    onClose: () => void;
}

export const InsertTableDialog: Component<InsertTableDialogProps> = (props) => {
    const cmd = createEditorCommands();
    /* What Word's dialog starts with. */
    const [columns, setColumns] = createSignal(5);
    const [rows, setRows] = createSignal(2);
    const [error, setError] = createSignal<string>();

    createEffect(() => {
        if (props.open) setError(undefined);
    });

    const whole = (n: number) => Number.isInteger(n) && n > 0 && n < 2 ** 32;
    const insert = async () => {
        if (!whole(columns()) || !whole(rows())) {
            setError('Type a whole number of columns and rows, 1 or more.');
            return;
        }
        const evt = await cmd.insertTableAtCaret(rows(), columns());
        if (evt.type === 'ERROR') setError(refusalText(evt));
        else props.onClose();
    };

    return (
        <Dialog
            open={props.open}
            title="Insert table"
            onClose={props.onClose}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        Cancel
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="button"
                        onClick={() => void insert()}
                    >
                        Insert
                    </button>
                </>
            }
        >
            <div
                class="nge-form"
                onKeyDown={(e) => {
                    if (e.key !== 'Enter' || e.isComposing) return;
                    e.preventDefault();
                    void insert();
                }}
            >
                <label class="nge-form__row">
                    <span class="nge-form__label">Columns</span>
                    <NumberField
                        class="nge-form__input"
                        min="1"
                        value={columns()}
                        onNumber={setColumns}
                        autofocus
                    />
                </label>
                <label class="nge-form__row">
                    <span class="nge-form__label">Rows</span>
                    <NumberField class="nge-form__input" min="1" value={rows()} onNumber={setRows} />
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
