/**
 * ReviewerDialog — "Your name" of the settings (issue #1169): the name on
 * one's comments, answers and recorded changes. Those already in the document
 * keep the one they were written under.
 */
import { createEffect, createSignal, createUniqueId, on, type Component } from 'solid-js';
import { Dialog } from './Dialog';
import { focusEditorInput } from './focus';
import { t } from './language';
import { nameReviewer, reviewerName } from './reviewer';

export interface ReviewerDialogProps {
    open: boolean;
    onClose: () => void;
}

export const ReviewerDialog: Component<ReviewerDialogProps> = (props) => {
    const id = createUniqueId();
    const [typed, setTyped] = createSignal('');
    createEffect(on(() => props.open, (open) => open && setTyped(reviewerName())));
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    return (
        <Dialog
            open={props.open}
            title={t('Your name')}
            size="sm"
            onClose={close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button class="nge-btn nge-btn--primary" type="submit" form={id}>
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={id}
                class="nge-form"
                onSubmit={(e) => {
                    e.preventDefault();
                    nameReviewer(typed());
                    close();
                }}
            >
                <div class="nge-form__row nge-form__row--block">
                    <label class="nge-form__label" for={`${id}-name`}>
                        {t('Name')}
                    </label>
                    <input
                        id={`${id}-name`}
                        class="nge-form__input"
                        type="text"
                        dir="auto"
                        autofocus
                        autocomplete="name"
                        spellcheck={false}
                        aria-describedby={`${id}-hint`}
                        value={typed()}
                        onInput={(e) => setTyped(e.currentTarget.value)}
                    />
                    <span class="nge-form__hint" id={`${id}-hint`}>
                        {t(
                            'It stands on your comments, answers and recorded changes, also in the saved file. This browser remembers it.',
                        )}
                    </span>
                </div>
            </form>
        </Dialog>
    );
};
