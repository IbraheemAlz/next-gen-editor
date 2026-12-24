/**
 * AltTextDialog — what somebody who cannot see the selected picture is told
 * about it (issue #896): a description, or "Mark as decorative", which lets a
 * screen reader pass it over. OK is ONE `Command::SetImageAltText`, one undo
 * step; nothing is sent when nothing was changed.
 *
 * The box is there at once, so what is typed right behind the click lands in
 * it: the engine's answer (`getPictureDetails`) fills only what the user has
 * not touched. A decorative picture keeps its text, greyed out as in Word, for
 * the day the mark goes.
 */
import {
    Show,
    createEffect,
    createSignal,
    createUniqueId,
    on,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    shortcutChord,
    useEngine,
    type PictureAddress,
    type PictureDetails,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
import { pictureToolsFor } from './pictureToolsState';
import './OptionsForm.css';
import './AltTextDialog.css';

export interface AltTextDialogProps {
    open: boolean;
    onClose: () => void;
}

export const AltTextDialog: Component<AltTextDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = pictureToolsFor(useEngine());
    const id = createUniqueId();
    /* What the user changed; the rest is the engine's. */
    const [typed, setTyped] = createSignal<string | undefined>(undefined);
    const [marked, setMarked] = createSignal<boolean | undefined>(undefined);
    const [told, setTold] = createSignal<PictureDetails | undefined>(undefined);
    const [message, setMessage] = createSignal('');
    let picture: PictureAddress | undefined;
    let loaded: Promise<void> = Promise.resolve();
    let sending = false;

    const text = (): string => typed() ?? told()?.description ?? '';
    const decorative = (): boolean => marked() ?? told()?.decorative ?? false;
    /* A picture in the old VML form has no place for the mark. */
    const canMark = (): boolean => told() === undefined || told()?.decorative !== undefined;

    const load = async (): Promise<void> => {
        if (!picture) return;
        const evt = await cmd.getPictureDetails(picture);
        if (!props.open) return;
        if (evt.type !== 'PICTURE_DETAILS') {
            if (evt.type === 'ERROR') setMessage(refusalText(evt));
            return;
        }
        setTold(evt.details);
        if (!evt.details) setMessage(t('This picture is no longer in the document.'));
    };
    const ask = (): void => {
        /* An engine that stops does not answer; the recovered one is asked. */
        loaded = load().catch(() => undefined);
    };

    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                picture = tools.picture();
                setTyped(undefined);
                setMarked(undefined);
                setTold(undefined);
                setMessage('');
                sending = false;
                ask();
            },
        ),
    );
    createEffect(on(state.lastRecovery, () => props.open && ask(), { defer: true }));

    const close = (): void => {
        props.onClose();
        focusEditorInput();
    };

    const apply = async (): Promise<void> => {
        if (sending || !picture) return;
        sending = true;
        try {
            await loaded;
            const now = told();
            if (!props.open || !now) return;
            const same =
                text() === (now.description ?? '') && decorative() === (now.decorative ?? false);
            const evt = same ? undefined : await cmd.setImageAltText(picture, text(), decorative());
            if (evt?.type === 'ERROR') setMessage(refusalText(evt));
            else close();
        } catch {
            setMessage(t('Nothing was changed because the editor restarted. Try again.'));
        } finally {
            sending = false;
        }
    };

    return (
        <Dialog
            open={props.open}
            title={t('Alt Text')}
            onClose={close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        data-nge-command="SET_IMAGE_ALT_TEXT"
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form"
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <div class="nge-form__row nge-form__row--block">
                    <label class="nge-form__label" for={`${id}-text`}>
                        {t('Describe this for somebody who cannot see it')}
                    </label>
                    <textarea
                        id={`${id}-text`}
                        class="nge-alt-text__box"
                        rows={4}
                        dir="auto"
                        autofocus
                        aria-describedby={`${id}-hint`}
                        disabled={decorative()}
                        value={text()}
                        onInput={(e) => {
                            setMessage('');
                            setTyped(e.currentTarget.value);
                        }}
                        onKeyDown={(e) => {
                            /* Enter writes a line, as in Word; with Ctrl or
                               Cmd it is OK. */
                            if (e.key !== 'Enter' || shortcutChord(e) !== 'ctrl') return;
                            e.preventDefault();
                            void apply();
                        }}
                    />
                    <span class="nge-form__hint" id={`${id}-hint`}>
                        {t('One or two sentences: what is shown, where, and what happens.')}
                    </span>
                </div>
                <Show when={canMark()}>
                    <div>
                        <label class="nge-options__check">
                            <input
                                type="checkbox"
                                aria-describedby={`${id}-mark`}
                                checked={decorative()}
                                onChange={(e) => {
                                    setMessage('');
                                    setMarked(e.currentTarget.checked);
                                }}
                            />
                            <span>{t('Mark as decorative')}</span>
                        </label>
                        <span class="nge-form__hint" id={`${id}-mark`}>
                            {t(
                                'It adds nothing to the text, like a border: screen readers pass it over.',
                            )}
                        </span>
                    </div>
                </Show>
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
