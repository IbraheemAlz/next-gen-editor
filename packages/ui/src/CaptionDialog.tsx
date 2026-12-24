/**
 * CaptionDialog — Word's Insert Caption (issue #866): a numbered label for
 * the selected picture, the table the caret is in, or the caret's
 * paragraph. The first line shows the caption as it will read; its number
 * is the engine's. "Include chapter number" counts it in its chapter:
 * "Figure 2-1" (issue #1035).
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
    type CaptionChapter,
    type CaptionLabel,
    type CaptionNumber,
    type CaptionSubject,
} from '@nge/core';
import {
    chapterPart,
    NUMBERS,
    numbered,
    offeredLabels,
    SEPARATORS,
    suggested,
} from './captionModel';
import { Dialog } from './Dialog';
import { createAnswer, createQuestion } from './dialogAnswer';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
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

const LEVELS = [1, 2, 3, 4, 5, 6, 7, 8, 9];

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
    /** Counted in its chapter, which begins with a heading of `level`. */
    const [inChapter, setInChapter] = createSignal(false);
    const [level, setLevel] = createSignal(1);
    const [separator, setSeparator] = createSignal<CaptionChapter['separator']>('Hyphen');
    /** Its number there; `null`: the text has no such heading. */
    const [chapter, setChapter] = createSignal<{ above: string; below: string } | null>();
    let last: string | undefined;
    /** What was chosen before it was: a suggestion does not undo a choice. */
    let chosen = { label: false, place: false };

    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const answer = createAnswer(close);

    const label = () => (choice() === NEW_LABEL ? ownLabel() : choice()).trim();

    /** Why it cannot be counted in a chapter, or what its number lacks. */
    const chapterHint = (): string => {
        const found = inChapter() ? chapter() : undefined;
        if (found === undefined) return '';
        const n = level();
        if (found === null) return t('There is no Heading {n} in the text to count from.', { n });
        return (above() ? found.above : found.below) === '0'
            ? t(
                  'Heading {n} has no number here, so the chapter reads 0. Number the headings first.',
                  { n },
              )
            : '';
    };

    const read = async () => {
        const evt = await cmd.getCaptionContext(undefined, inChapter() ? level() : undefined);
        if (evt.type !== 'CAPTION_CONTEXT') {
            if (evt.type === 'ERROR') answer.say(refusalText(evt));
            return;
        }
        setChapter(evt.chapter ?? null);
        const labels = offeredLabels(evt.labels, evt.rtl);
        const start = suggested(evt.subject, evt.rtl, labels, last);
        setUsed(evt.labels);
        setSubject(evt.subject);
        setOffered(labels);
        if (!chosen.label) setChoice(start.label);
        if (!chosen.place) setAbove(start.above);
    };
    /** The number of the chapter chosen last: Enter can come before it. */
    let counted: Promise<void> = Promise.resolve();
    const askAgain = () => {
        setChapter(undefined);
        counted = read().catch(() => undefined);
    };
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setText('');
                setOwnLabel('');
                answer.say('');
                chosen = { label: false, place: false };
            },
        ),
    );
    /** What a caption would caption. */
    const told = createQuestion(() => props.open, read);

    /** It cannot be counted in a chapter: there is none. */
    const nowhere = () => inChapter() && chapter() === null;
    const chapterShown = () => {
        const found = inChapter() ? chapter() : undefined;
        return found ? chapterPart(found, above(), separator()) : '';
    };

    const insert = () =>
        answer.send(async () => {
            await told();
            await counted;
            if (gate.locked() || nowhere()) return false;
            if (label() === '') {
                answer.say(t('Enter a label.'));
                return false;
            }
            const evt = await cmd.insertCaption({
                label: label(),
                text: text(),
                number: number(),
                above: above(),
                withoutLabel: withoutLabel(),
                chapter: inChapter() ? { level: level(), separator: separator() } : undefined,
            });
            if (evt.type !== 'ERROR') last = label();
            return evt;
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
                        disabled={gate.locked() || nowhere()}
                        title={
                            nowhere()
                                ? chapterHint()
                                : gate.title(t('Insert the caption; the ones behind it count on'))
                        }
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
                                chapter: chapterShown(),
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
                            answer.say('');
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
                                answer.say('');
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
                <label class="nge-refs__check">
                    <input
                        type="checkbox"
                        checked={inChapter()}
                        onChange={(e) => {
                            setInChapter(e.currentTarget.checked);
                            askAgain();
                        }}
                    />
                    {t('Include chapter number')}
                </label>
                <Show when={inChapter()}>
                    <label class="nge-refs__field">
                        <span class="nge-form__label">{t('Chapter starts with')}</span>
                        <select
                            class="nge-form__input"
                            value={level()}
                            onChange={(e) => {
                                setLevel(Number(e.currentTarget.value));
                                askAgain();
                            }}
                        >
                            <For each={LEVELS}>
                                {(n) => <option value={n}>{t('Heading {n}', { n })}</option>}
                            </For>
                        </select>
                    </label>
                    <label class="nge-refs__field">
                        <span class="nge-form__label">{t('Separator')}</span>
                        <select
                            class="nge-form__input"
                            value={separator()}
                            onChange={(e) =>
                                setSeparator(
                                    e.currentTarget.value as CaptionChapter['separator'],
                                )
                            }
                        >
                            <For each={SEPARATORS}>
                                {(s) => <option value={s.separator}>{t(s.shown)}</option>}
                            </For>
                        </select>
                    </label>
                    <p class="nge-form__message" role="status">
                        {chapterHint()}
                    </p>
                </Show>
                <p class="nge-form__message" id={`${id}-message`} role="alert">
                    {answer.problem()}
                </p>
            </form>
        </Dialog>
    );
};
