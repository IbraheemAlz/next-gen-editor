/**
 * Review > Restrict Editing (issues #447 / #1343), as in Word: what others may
 * do in the document, with a password or without; and the end of that. Two
 * doors, one box: the button on the Review tab and the badge in the status bar
 * (`ProtectionBadge`) ask for it, `RestrictEditingDialog` is mounted once.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    For,
    on,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    onUiRequest,
    requestUi,
    useEngine,
    type ProtectionMode,
} from '@nge/core';
import { Dialog } from './Dialog';
import { Icon } from './icons';
import { t } from './language';
import { PROTECTION_LABELS } from './ProtectionBadge';
import { protectionGate } from './protectionGate';
import { createRestrictFlow, type RestrictBox } from './restrictEditing';
import './OptionsForm.css';
import './RestrictEditing.css';

/** Word's four, in the order of the strictest first. */
const KINDS: readonly { mode: ProtectionMode; label: string; hint: string }[] = [
    {
        mode: 'readOnly',
        label: 'No changes (read only)',
        hint: 'It can be read, but not edited.',
    },
    {
        mode: 'comments',
        label: 'Comments only',
        hint: 'Comments can be added. The text stays as it is.',
    },
    {
        mode: 'trackedChanges',
        label: 'Tracked changes only',
        hint: 'It can be edited, and every change is marked.',
    },
    {
        mode: 'forms',
        label: 'Filling in forms',
        hint: 'Only form fields and content controls can be filled in.',
    },
];

/** The engine's limit (`bridge::Password::MAX_UNITS`). */
const MAX_LENGTH = 255;

export const RestrictEditingButton: Component = () => {
    const engine = useEngine();
    const state = createEditorState();
    const gate = protectionGate(state, 'protectDocument');
    /** Its other half, "Stop protection", is always there. */
    const blocked = () => (state.protection() === undefined ? gate.refusal()?.title : undefined);
    return (
        <button
            class="nge-btn"
            type="button"
            aria-haspopup="dialog"
            aria-pressed={state.protection() !== undefined}
            title={blocked() ?? t('Choose what others may change in this document')}
            disabled={state.selection() === undefined || blocked() !== undefined}
            onClick={() => requestUi(engine, 'restrict-editing')}
        >
            <Icon name="lock" />
            <span class="nge-btn__word">{t('Restrict Editing')}</span>
        </button>
    );
};

export const RestrictEditingDialog: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const [box, setBox] = createSignal<RestrictBox | undefined>();
    const [mode, setMode] = createSignal<ProtectionMode>('readOnly');
    const [password, setPassword] = createSignal('');
    const [again, setAgain] = createSignal('');
    let firstBox: HTMLInputElement | undefined;
    let againBox: HTMLInputElement | undefined;
    const flow = createRestrictFlow({
        stop: (typed) => cmd.stopProtection(typed),
        protect: (kind, typed) => cmd.protectDocument(kind, typed),
        onBox: setBox,
    });
    onCleanup(onUiRequest(useEngine(), 'restrict-editing', flow.open));

    const isOpen = createMemo(() => box() !== undefined);
    /* What the box was opened about: the answer that ends it changes the
     * document before the box is gone. */
    const stopping = createMemo<ProtectionMode | undefined>(
        (before) => (isOpen() && before !== undefined ? before : state.protection()),
    );
    const asksPassword = createMemo(() => box()?.asksPassword === true);

    /* Nothing typed outlives the box. */
    createEffect(
        on(isOpen, () => {
            setPassword('');
            setAgain('');
            setMode('readOnly');
        }),
    );
    createEffect(() => {
        if (asksPassword()) firstBox?.focus();
    });
    /* Word says so too, and a box that is shut has nothing to say. */
    const retype = (field: HTMLInputElement | undefined) => {
        field?.focus();
        field?.select();
    };

    const passwordBox = (
        name: string,
        label: () => string,
        value: () => string,
        set: (text: string) => void,
        ref: (el: HTMLInputElement) => void,
    ) => (
        <div class="nge-form__row">
            <label class="nge-form__label" for={`${id}-${name}`}>
                {label()}
            </label>
            <input
                ref={ref}
                id={`${id}-${name}`}
                class="nge-form__input"
                type="password"
                autocomplete="new-password"
                maxLength={MAX_LENGTH}
                aria-describedby={`${id}-hint`}
                value={value()}
                onInput={(e) => {
                    set(e.currentTarget.value);
                    flow.typed();
                }}
            />
        </div>
    );

    const submit = async () => {
        if (stopping() !== undefined) {
            await flow.stop(password());
            if (box()?.error !== undefined) retype(firstBox);
            return;
        }
        /* Enter behind the first one goes on to the second. */
        if (password() !== '' && again() === '') againBox?.focus();
        await flow.protect(mode(), password(), again());
    };

    return (
        <Dialog
            open={isOpen()}
            title={t('Restrict Editing')}
            onClose={flow.close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={() => flow.close()}>
                        {t('Cancel')}
                    </button>
                    <Show
                        when={stopping() !== undefined}
                        fallback={
                            <button
                                class="nge-btn nge-btn--primary"
                                type="submit"
                                form={`${id}-form`}
                                data-nge-command="PROTECT_DOCUMENT"
                            >
                                {t('Start protection')}
                            </button>
                        }
                    >
                        <button
                            class="nge-btn nge-btn--primary"
                            type="submit"
                            form={`${id}-form`}
                            data-nge-command="STOP_PROTECTION"
                        >
                            {t('Stop protection')}
                        </button>
                    </Show>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form"
                onSubmit={(e) => {
                    e.preventDefault();
                    void submit();
                }}
            >
                <Show
                    when={stopping()}
                    fallback={
                        <>
                            <div
                                class="nge-restrict"
                                role="radiogroup"
                                aria-label={t('What others may do in this document')}
                            >
                                <For each={KINDS}>
                                    {(kind, i) => (
                                        <label class="nge-options__check nge-restrict__kind">
                                            <input
                                                type="radio"
                                                name={`${id}-kind`}
                                                autofocus={i() === 0}
                                                checked={mode() === kind.mode}
                                                onChange={() => setMode(kind.mode)}
                                            />
                                            <span>
                                                {t(kind.label)}
                                                <span class="nge-form__hint nge-restrict__hint">
                                                    {t(kind.hint)}
                                                </span>
                                            </span>
                                        </label>
                                    )}
                                </For>
                            </div>
                            {passwordBox(
                                'password',
                                () => t('Password (optional)'),
                                password,
                                setPassword,
                                () => {},
                            )}
                            {passwordBox(
                                'again',
                                () => t('Reenter password'),
                                again,
                                setAgain,
                                (el) => (againBox = el),
                            )}
                            <span class="nge-form__hint" id={`${id}-hint`}>
                                {t(
                                    'With a password, only who knows it can end this. The file is not encrypted: anybody can open and read it. What was done so far cannot be undone afterwards.',
                                )}
                            </span>
                        </>
                    }
                >
                    {(kind) => (
                        <>
                            <p class="nge-restrict__text">{t(PROTECTION_LABELS[kind()].hint)}</p>
                            <Show when={asksPassword()}>
                                {passwordBox(
                                    'password',
                                    () => t('Password'),
                                    password,
                                    setPassword,
                                    (el) => (firstBox = el),
                                )}
                                <span class="nge-form__hint" id={`${id}-hint`}>
                                    {t('Capital and small letters are different.')}
                                </span>
                            </Show>
                        </>
                    )}
                </Show>
                <p class="nge-form__message" role="alert">
                    {box()?.error}
                </p>
            </form>
        </Dialog>
    );
};
