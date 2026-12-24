/**
 * InsertTableDialog — a table of any size (issue #1049): the numbers of its
 * columns and rows, at the caret.
 */
import { createEffect, createSignal, createUniqueId, on, type Component } from 'solid-js';
import { createEditorCommands } from '@nge/core';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { focusEditorInput } from './focus';
import { t } from './language';
import { LIMITS, typedSize } from './tableSizeModel';
import './OptionsForm.css';

export interface InsertTableDialogProps {
    open: boolean;
    onClose: () => void;
}

export const InsertTableDialog: Component<InsertTableDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const id = createUniqueId();
    const [cols, setCols] = createSignal('');
    const [rows, setRows] = createSignal('');
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const { problem, say, busy, send } = createAnswer(close);

    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                /* What Word's dialog starts with. */
                setCols('5');
                setRows('2');
                say('');
            },
        ),
    );

    const apply = () => {
        const size = typedSize(cols(), rows());
        if ('refusal' in size) say(size.refusal);
        else void send(() => cmd.insertTableAtCaret(size.rows, size.cols));
    };
    const field = (
        of: keyof typeof LIMITS,
        label: string,
        value: () => string,
        set: (v: string) => void,
    ) => (
        <>
            <label class="nge-form__label" for={`${id}-${of}`}>
                {label}
            </label>
            <input
                id={`${id}-${of}`}
                class="nge-form__input"
                type="number"
                min={1}
                max={LIMITS[of]}
                step={1}
                value={value()}
                onInput={(e) => {
                    set(e.currentTarget.value);
                    say('');
                }}
            />
        </>
    );

    return (
        <Dialog
            open={props.open}
            title={t('Insert Table')}
            onClose={close}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={busy()}
                        data-nge-command="INSERT_TABLE_AT_CARET"
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    apply();
                }}
            >
                <div class="nge-options__grid nge-options__grid--names">
                    {field('cols', t('Columns'), cols, setCols)}
                    {field('rows', t('Rows'), rows, setRows)}
                </div>
                <p class="nge-form__message" role="alert">
                    <bdi>{problem()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
