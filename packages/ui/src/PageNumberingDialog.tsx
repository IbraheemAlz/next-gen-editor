/**
 * PageNumberingDialog — Word's "Page Number Settings" (issue #1050) for the
 * section of the caret: how its pages are counted, and whether the number of
 * their chapter stands in front (issue #1194). A draft until OK, which sends
 * ONE `Command::SetPageNumbering`.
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
import { createEditorCommands, createEditorState, type CaptionChapter } from '@nge/core';
import { CHAPTER_LEVELS, SEPARATORS } from './captionModel';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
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
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const { problem, say, busy, send } = createAnswer(close);

    /* The section as the dialog opens; later selection events must not take
       the user's draft away. */
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setDraft(numberingDraft(state.sectionGeometry()));
                say('');
            },
        ),
    );

    const edit = (change: Partial<NumberingDraft>) => {
        setDraft({ ...draft(), ...change });
        say('');
    };
    const apply = () => {
        const first = firstNumber(draft());
        if ('refusal' in first) say(first.refusal);
        else {
            const { format, inChapter, chapter } = draft();
            const counted = inChapter ? chapter : undefined;
            void send(() => cmd.setPageNumbering(format, first.startAt, counted));
        }
    };
    const editChapter = (change: Partial<CaptionChapter>) =>
        edit({ chapter: { ...draft().chapter, ...change } });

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
                        disabled={busy()}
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
                    apply();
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
                    <div class="nge-options__group">
                        <label class="nge-options__check">
                            <input
                                type="checkbox"
                                checked={draft().inChapter}
                                onChange={(e) => edit({ inChapter: e.currentTarget.checked })}
                            />
                            <span>{t('Include chapter number')}</span>
                        </label>
                    </div>
                    <Show when={draft().inChapter}>
                        <label class="nge-form__label" for={`${id}-level`}>
                            {t('Chapter starts with')}
                        </label>
                        <select
                            id={`${id}-level`}
                            class="nge-form__input"
                            value={draft().chapter.level}
                            aria-describedby={`${id}-chapter`}
                            onChange={(e) => editChapter({ level: Number(e.currentTarget.value) })}
                        >
                            <For each={CHAPTER_LEVELS}>
                                {(n) => <option value={n}>{t('Heading {n}', { n })}</option>}
                            </For>
                        </select>
                        <label class="nge-form__label" for={`${id}-separator`}>
                            {t('Separator')}
                        </label>
                        <select
                            id={`${id}-separator`}
                            class="nge-form__input"
                            value={draft().chapter.separator}
                            onChange={(e) =>
                                editChapter({
                                    separator: e.currentTarget.value as CaptionChapter['separator'],
                                })
                            }
                        >
                            <For each={SEPARATORS}>
                                {(s) => <option value={s.separator}>{t(s.shown)}</option>}
                            </For>
                        </select>
                        <span class="nge-form__hint nge-options__group" id={`${id}-chapter`}>
                            {t(
                                'The number of the last Heading {n} goes in front. Where that heading has none, the page number stands alone.',
                                { n: draft().chapter.level },
                            )}
                        </span>
                    </Show>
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
                    <bdi>{problem()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
