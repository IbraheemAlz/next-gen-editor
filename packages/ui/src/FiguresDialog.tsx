/**
 * FiguresDialog — Word's Insert Table of Figures (issue #866): the captions
 * of one label with their pages, at the caret. It is a `TOC` field: F9
 * rebuilds it.
 */
import { createSignal, createUniqueId, For, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { Dialog } from './Dialog';
import { createAnswer, createQuestion } from './dialogAnswer';
import { focusEditorInput } from './focus';
import { t } from './language';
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

    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const answer = createAnswer(close);

    const read = async () => {
        const evt = await cmd.getCaptionContext();
        const used = evt.type === 'CAPTION_CONTEXT' ? evt.labels.map((l) => l.label) : [];
        setLabels(used);
        setLabel(used[0] ?? '');
        answer.say(
            used.length === 0
                ? t('No captions yet. Add one with References > Caption.')
                : '',
        );
    };
    const told = createQuestion(() => props.open, read);

    const insert = () =>
        answer.send(async () => {
            await told();
            if (gate.locked() || label() === '') return false;
            return cmd.insertTableOfFigures(label(), withNumber());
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
                    {answer.problem()}
                </p>
            </form>
        </Dialog>
    );
};
