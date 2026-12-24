/**
 * FiguresDialog — Word's Insert Table of Figures (issue #866): the captions
 * of one label with their pages, at the caret. It is a `TOC` field: F9
 * rebuilds it.
 */
import { createEffect, createSignal, createUniqueId, For, on, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
import { oneAtATime } from './oneAtATime';
import { protectionGate } from './protectionGate';
import './References.css';

export interface FiguresDialogProps {
    open: boolean;
    onClose: () => void;
}

export const FiguresDialog: Component<FiguresDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const gate = protectionGate(state, 'insertTableOfFigures');
    const [labels, setLabels] = createSignal<string[]>([]);
    const [label, setLabel] = createSignal('');
    const [withNumber, setWithNumber] = createSignal(true);
    const [message, setMessage] = createSignal('');

    const read = async () => {
        const evt = await cmd.getCaptionContext();
        const used = evt.type === 'CAPTION_CONTEXT' ? evt.labels.map((l) => l.label) : [];
        setLabels(used);
        setLabel(used[0] ?? '');
        setMessage(
            used.length === 0
                ? t('No captions yet. Add one with References > Caption.')
                : '',
        );
    };
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (open) void read();
            },
        ),
    );

    const close = () => {
        props.onClose();
        focusEditorInput();
    };

    const insert = oneAtATime(async () => {
        if (gate.locked() || label() === '') return;
        const evt = await cmd.insertTableOfFigures(label(), withNumber());
        if (evt.type === 'ERROR') {
            setMessage(refusalText(evt));
            return;
        }
        close();
    });

    return (
        <Dialog
            open={props.open}
            title={t('Table of figures')}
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
                        disabled={gate.locked() || label() === ''}
                        title={gate.title(t('Insert the table; F9 updates it'))}
                    >
                        {t('Insert')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form nge-refs"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void insert();
                }}
            >
                <label class="nge-refs__field">
                    <span class="nge-form__label">{t('Captions')}</span>
                    <select
                        class="nge-form__input"
                        autofocus
                        disabled={labels().length === 0}
                        aria-describedby={`${id}-message`}
                        onChange={(e) => setLabel(e.currentTarget.value)}
                    >
                        <For each={labels()}>
                            {(l) => (
                                <option value={l} dir="auto" selected={l === label()}>
                                    {l}
                                </option>
                            )}
                        </For>
                    </select>
                </label>
                <label class="nge-refs__check">
                    <input
                        type="checkbox"
                        checked={withNumber()}
                        onChange={(e) => setWithNumber(e.currentTarget.checked)}
                    />
                    {t('Include label and number')}
                </label>
                <p class="nge-form__message" id={`${id}-message`} role="status">
                    {message()}
                </p>
            </form>
        </Dialog>
    );
};
