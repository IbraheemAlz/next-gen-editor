/**
 * CaptionDialog — Word's Insert Caption (issue #866): a numbered label for
 * the selected picture, the table the caret is in, or the caret's
 * paragraph. The first line shows the caption as it will read; its number
 * is the engine's.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    For,
    on,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type CaptionLabel,
    type CaptionNumber,
    type CaptionSubject,
} from '@nge/core';
import { NUMBERS, numbered, offeredLabels, suggested } from './captionModel';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
import { oneAtATime } from './oneAtATime';
import { protectionGate } from './protectionGate';
import './References.css';

export interface CaptionDialogProps {
    open: boolean;
    onClose: () => void;
}

/** Where the caption goes, `above` or below what it is about. */
const PLACES: Record<CaptionSubject, { readonly above: string; readonly below: string }> = {
    Picture: { above: 'Above the picture', below: 'Below the picture' },
    Table: { above: 'Above the table', below: 'Below the table' },
    Text: { above: 'Above this paragraph', below: 'Below this paragraph' },
};

/** The choice in the label list that asks for a new one. */
const NEW_LABEL = '';

export const CaptionDialog: Component<CaptionDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const gate = protectionGate(state, 'insertCaption');
    const [used, setUsed] = createSignal<CaptionLabel[]>([]);
    const [offered, setOffered] = createSignal<string[]>(offeredLabels([], false));
    const [subject, setSubject] = createSignal<CaptionSubject>('Text');
    const [choice, setChoice] = createSignal(offered()[0] ?? NEW_LABEL);
    const [ownLabel, setOwnLabel] = createSignal('');
    const [text, setText] = createSignal('');
    const [number, setNumber] = createSignal<CaptionNumber>('Arabic');
    const [above, setAbove] = createSignal(false);
    const [withoutLabel, setWithoutLabel] = createSignal(false);
    const [message, setMessage] = createSignal('');
    let last: string | undefined;
    /** What a caption would caption is known: Enter can come before it. */
    let ready: Promise<void> = Promise.resolve();
    /** What was chosen before it was: a suggestion does not undo a choice. */
    let chosen = { label: false, place: false };

    const label = () => (choice() === NEW_LABEL ? ownLabel() : choice()).trim();

    const read = async () => {
        const evt = await cmd.getCaptionContext();
        if (evt.type !== 'CAPTION_CONTEXT') {
            if (evt.type === 'ERROR') setMessage(refusalText(evt));
            return;
        }
        const labels = offeredLabels(evt.labels, evt.rtl);
        const start = suggested(evt.subject, evt.rtl, labels, last);
        setUsed(evt.labels);
        setSubject(evt.subject);
        setOffered(labels);
        if (!chosen.label) setChoice(start.label);
        if (!chosen.place) setAbove(start.above);
    };
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setText('');
                setOwnLabel('');
                setMessage('');
                chosen = { label: false, place: false };
                ready = read();
            },
        ),
    );

    const close = () => {
        props.onClose();
        focusEditorInput();
    };

    const insert = oneAtATime(async () => {
        await ready;
        if (gate.locked()) return;
        if (label() === '') {
            setMessage(t('Enter a label.'));
            return;
        }
        const evt = await cmd.insertCaption({
            label: label(),
            text: text(),
            number: number(),
            above: above(),
            withoutLabel: withoutLabel(),
        });
        if (evt.type === 'ERROR') {
            setMessage(refusalText(evt));
            return;
        }
        last = label();
        close();
    });

    return (
        <Dialog
            open={props.open}
            title={t('Caption')}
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
                        disabled={gate.locked()}
                        title={gate.title(t('Insert the caption; the ones behind it count on'))}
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
                <div class="nge-refs__field">
                    <label class="nge-form__label" for={`${id}-text`}>
                        {t('Caption')}
                    </label>
                    <span class="nge-refs__caption" dir="auto">
                        <output class="nge-refs__number" for={`${id}-text`}>
                            {numbered(used(), {
                                label: label(),
                                number: number(),
                                above: above(),
                                withoutLabel: withoutLabel(),
                            })}
                        </output>
                        <input
                            id={`${id}-text`}
                            class="nge-form__input"
                            type="text"
                            dir="auto"
                            autofocus
                            autocomplete="off"
                            aria-describedby={`${id}-message`}
                            value={text()}
                            onInput={(e) => setText(e.currentTarget.value)}
                        />
                    </span>
                </div>
                <label class="nge-refs__field">
                    <span class="nge-form__label">{t('Label')}</span>
                    <select
                        class="nge-form__input"
                        value={choice()}
                        onChange={(e) => {
                            chosen.label = true;
                            setChoice(e.currentTarget.value);
                            setMessage('');
                        }}
                    >
                        <For each={offered()}>
                            {(l) => (
                                <option value={l} dir="auto" selected={l === choice()}>
                                    {l}
                                </option>
                            )}
                        </For>
                        <option value={NEW_LABEL} selected={choice() === NEW_LABEL}>
                            {t('New label…')}
                        </option>
                    </select>
                </label>
                <Show when={choice() === NEW_LABEL}>
                    <label class="nge-refs__field">
                        <span class="nge-form__label">{t('New label')}</span>
                        <input
                            class="nge-form__input"
                            type="text"
                            dir="auto"
                            autocomplete="off"
                            value={ownLabel()}
                            onInput={(e) => {
                                chosen.label = true;
                                setOwnLabel(e.currentTarget.value);
                                setMessage('');
                            }}
                        />
                    </label>
                </Show>
                <label class="nge-refs__field">
                    <span class="nge-form__label">{t('Numbers')}</span>
                    <select
                        class="nge-form__input"
                        value={number()}
                        onChange={(e) => setNumber(e.currentTarget.value as CaptionNumber)}
                    >
                        <For each={NUMBERS}>
                            {(n) => <option value={n.number}>{n.shown}</option>}
                        </For>
                    </select>
                </label>
                <div class="nge-refs__line">
                    <span id={`${id}-place`}>{t('Place')}</span>
                    <span
                        class="nge-refs__choices"
                        role="radiogroup"
                        aria-labelledby={`${id}-place`}
                    >
                        <For each={[true, false]}>
                            {(up) => (
                                <label class="nge-refs__check">
                                    <input
                                        type="radio"
                                        name={`${id}-place`}
                                        checked={above() === up}
                                        onChange={() => {
                                            chosen.place = true;
                                            setAbove(up);
                                        }}
                                    />
                                    {t(PLACES[subject()][up ? 'above' : 'below'])}
                                </label>
                            )}
                        </For>
                    </span>
                </div>
                <label class="nge-refs__check">
                    <input
                        type="checkbox"
                        checked={withoutLabel()}
                        onChange={(e) => setWithoutLabel(e.currentTarget.checked)}
                    />
                    {t('Number only, without the label')}
                </label>
                <p class="nge-form__message" id={`${id}-message`} role="alert">
                    {message()}
                </p>
            </form>
        </Dialog>
    );
};
