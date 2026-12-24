/**
 * FilePasswordDialog - issue #445: the password the document is saved with,
 * Word's "Encrypt Document". What it asks and what the answers do is
 * `filePassword.ts`.
 *
 * A document that has a password gets a button of its own for "none": two boxes
 * that open empty must not mean that Enter takes the password off.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    on,
    Show,
    type Component,
} from 'solid-js';
import { Dialog } from './Dialog';
import { passwordText, type PasswordBox, type PasswordFlow } from './filePassword';
import { t } from './language';
import './OptionsForm.css';

export interface FilePasswordDialogProps {
    /** `undefined` keeps it closed. */
    box: PasswordBox | undefined;
    flow: PasswordFlow;
    documentName?: string | undefined;
    /** The document has a password already. */
    protectedNow: boolean;
}

/** The engine's limit (`bridge::Password::MAX_UNITS`), Word's too. */
const MAX_LENGTH = 255;

export const FilePasswordDialog: Component<FilePasswordDialogProps> = (props) => {
    const id = createUniqueId();
    const [password, setPassword] = createSignal('');
    const [again, setAgain] = createSignal('');
    let againBox: HTMLInputElement | undefined;
    /* By value: it is one box until its question is answered, and must not open
     * again (and take the focus) when an answer did not do. */
    const isOpen = createMemo(() => props.box !== undefined);
    const saving = () => props.box?.question === 'save';

    /* Nothing typed outlives the box. */
    createEffect(
        on(isOpen, () => {
            setPassword('');
            setAgain('');
        }),
    );

    const box = (
        name: string,
        label: () => string,
        value: () => string,
        set: (text: string) => void,
        autofocus: boolean,
    ) => (
        <div class="nge-form__row">
            <label class="nge-form__label" for={`${id}-${name}`}>
                {label()}
            </label>
            <input
                ref={(el) => {
                    if (!autofocus) againBox = el;
                }}
                id={`${id}-${name}`}
                class="nge-form__input"
                type="password"
                autofocus={autofocus}
                autocomplete="new-password"
                maxLength={MAX_LENGTH}
                aria-describedby={`${id}-hint`}
                value={value()}
                onInput={(e) => {
                    set(e.currentTarget.value);
                    props.flow.typed();
                }}
            />
        </div>
    );

    return (
        <Dialog
            open={isOpen()}
            title={t(saving() ? 'Password needed' : 'Encrypt Document')}
            onClose={() => props.flow.cancel()}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={() => props.flow.cancel()}>
                        {t('Cancel')}
                    </button>
                    <Show when={props.protectedNow}>
                        <button
                            class="nge-btn"
                            type="button"
                            data-nge-command="SET_DOCUMENT_PASSWORD"
                            onClick={() => void props.flow.remove()}
                        >
                            {t(saving() ? 'Save without a password' : 'Remove password')}
                        </button>
                    </Show>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        data-nge-command="SET_DOCUMENT_PASSWORD"
                        disabled={password() === ''}
                    >
                        {t(saving() ? 'Save' : 'OK')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form"
                onSubmit={(e) => {
                    e.preventDefault();
                    /* Enter behind the first one goes on to the second. */
                    if (again() === '') againBox?.focus();
                    void props.flow.answer(password(), again());
                }}
            >
                <p class="nge-fm__pw-text">
                    {passwordText(
                        props.box?.question ?? 'change',
                        props.protectedNow,
                        props.documentName,
                    )}
                </p>
                {box('password', () => t('Password'), password, setPassword, true)}
                {box('again', () => t('Reenter password'), again, setAgain, false)}
                <span class="nge-form__hint" id={`${id}-hint`}>
                    {t(
                        'If you lose or forget the password, it cannot be recovered. Capital and small letters are different.',
                    )}
                    <Show when={!saving()}> {t('It takes effect when you save.')}</Show>
                </span>
                <p class="nge-form__message" role="alert">
                    {props.box?.error}
                </p>
            </form>
        </Dialog>
    );
};
