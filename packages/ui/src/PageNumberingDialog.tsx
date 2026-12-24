/**
 * PageNumberingDialog — Word's "Page Number Settings" (issue #1050) for the
 * section of the caret: how its pages are counted. A draft until OK, which
 * sends ONE `Command::SetPageNumbering`.
 */
import { createEffect, createSignal, createUniqueId, For, on, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
import {
    firstNumber,
    numberFormats,
    numberingDraft,
    START_AT,
    type NumberingDraft,
} from './pageNumbersModel';
import './OptionsForm.css';

export interface PageNumberingDialogProps {
    open: boolean;
    onClose: () => void;
}

export const PageNumberingDialog: Component<PageNumberingDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const [draft, setDraft] = createSignal<NumberingDraft>(numberingDraft(undefined));
    const [message, setMessage] = createSignal('');

    /* The section as the dialog opens; later selection events must not take
       the user's draft away. */
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setDraft(numberingDraft(state.sectionGeometry()));
                setMessage('');
            },
        ),
    );

    const edit = (change: Partial<NumberingDraft>) => {
        setDraft({ ...draft(), ...change });
        setMessage('');
    };
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const apply = async () => {
        const first = firstNumber(draft());
        if ('refusal' in first) {
            setMessage(first.refusal);
            return;
        }
        const evt = await cmd.setPageNumbering(draft().format, first.startAt);
        if (evt.type === 'ERROR') setMessage(refusalText(evt));
        else close();
    };

    return (
        <Dialog
            open={props.open}
            title={t('Page Number Settings')}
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
                        data-nge-command="SET_PAGE_NUMBERING"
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
                    void apply();
                }}
            >
                <div class="nge-options__grid nge-options__grid--names">
                    <label class="nge-form__label" for={`${id}-format`}>
                        {t('Number format')}
                    </label>
                    <select
                        id={`${id}-format`}
                        class="nge-form__input"
                        value={draft().format}
                        onChange={(e) => edit({ format: e.currentTarget.value })}
                    >
                        <For each={numberFormats(draft().format)}>
                            {(f) => <option value={f.id}>{t(f.label)}</option>}
                        </For>
                    </select>
                    <div
                        class="nge-options__group"
                        role="radiogroup"
                        aria-labelledby={`${id}-numbering`}
                    >
                        <div class="nge-form__sublabel" id={`${id}-numbering`}>
                            {t('Page numbering')}
                        </div>
                        <label class="nge-options__check">
                            <input
                                type="radio"
                                name={`${id}-numbering`}
                                checked={!draft().restarts}
                                onChange={() => edit({ restarts: false })}
                            />
                            <span>{t('Continue from previous section')}</span>
                        </label>
                        <label class="nge-options__check">
                            <input
                                type="radio"
                                name={`${id}-numbering`}
                                checked={draft().restarts}
                                onChange={() => edit({ restarts: true })}
                            />
                            <span>{t('Start at')}</span>
                            <input
                                class="nge-form__input"
                                type="number"
                                aria-label={t('First page number')}
                                min={START_AT.min}
                                max={START_AT.max}
                                step={1}
                                value={draft().start}
                                onInput={(e) =>
                                    edit({ restarts: true, start: e.currentTarget.value })
                                }
                            />
                        </label>
                    </div>
                </div>
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
