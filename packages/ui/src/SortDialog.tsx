/**
 * SortDialog — Word's Sort, by one to three keys read as text, numbers or
 * dates: the rows of a table (issue #864: the selected ones, or all of them
 * from a single cell) or the selected paragraphs, by all their text or by a
 * field between two tabs, commas or other characters (issue #921).
 *
 * Rows that repeat as header rows stay where they are whatever the box says
 * (the engine sees to it). Its openers name the gated commands.
 */
import { createEffect, createSignal, createUniqueId, For, Show, type Component } from 'solid-js';
import { createEditorCommands, type TableSortKind } from '@nge/core';
import { distributed } from './createTableTools';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { t } from './language';
import {
    firstLines,
    NO_KEY,
    paragraphKeys,
    rowKeys,
    separatorOf,
    SORT_LINES,
    sortChoices,
    startsWithHeading,
    withinChoices,
    type SeparatorKind,
    type SortLine,
    type SortTarget,
} from './sortForm';
import './TablePropertiesDialog.css';

export interface SortDialogProps {
    /** What is sorted, read when the dialog was opened; `undefined` = closed. */
    target: SortTarget | undefined;
    onClose: () => void;
}

export const SortDialog: Component<SortDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const [target, setTarget] = createSignal<SortTarget>();
    const [lines, setLines] = createSignal<SortLine[]>([]);
    const [separator, setSeparator] = createSignal<SeparatorKind>('TAB');
    const [other, setOther] = createSignal('');
    const [header, setHeader] = createSignal(false);
    const formId = createUniqueId();
    const answer = createAnswer(() => props.onClose());

    createEffect(() => {
        const t = props.target;
        setTarget(t);
        if (!t) return;
        setSeparator('TAB');
        setOther('');
        setLines(firstLines(t));
        setHeader(startsWithHeading(t));
        answer.say('');
    });

    const choices = () => {
        const t = target();
        return t ? sortChoices(t, separator()) : [];
    };
    const set = (line: number, change: Partial<SortLine>) =>
        setLines((all) => all.map((l, i) => (i === line ? { ...l, ...change } : l)));
    const separate = (kind: SeparatorKind) => {
        setSeparator(kind);
        setLines((all) => withinChoices(all, choices()));
    };
    /* How many fields another character makes, only the document knows. */
    const separateAt = async (text: string) => {
        setOther(text);
        const by = separatorOf('OTHER', text);
        const evt = await cmd.getTextFields(by?.kind === 'OTHER' ? by.character : undefined);
        if (evt.type !== 'TEXT_FIELDS' || !evt.fields || other() !== text) return;
        setTarget({ of: 'paragraphs', fields: evt.fields });
        separate('OTHER');
    };

    const apply = () => {
        const t = target();
        if (!t) return;
        const sorted = () => {
            if (t.of === 'paragraphs') {
                const by = separatorOf(separator(), other()) ?? { kind: 'PARAGRAPH' as const };
                return cmd.sortParagraphs(paragraphKeys(lines()), by, header());
            }
            const [from, to] = distributed('Rows', t.table);
            /* A heading only exists where the first row is part of the sort. */
            const heading = header() && from === 0;
            return cmd.sortTable(t.table.table_path, from, to, rowKeys(lines()), heading);
        };
        void answer.send(sorted);
    };

    return (
        <Dialog
            open={props.target !== undefined}
            title={t('Sort')}
            onClose={props.onClose}
            size="md"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={formId}
                        disabled={answer.busy()}
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={formId}
                class="nge-form"
                onSubmit={(e) => {
                    e.preventDefault();
                    apply();
                }}
            >
                <For each={SORT_LINES}>
                    {(line, i) => (
                        <fieldset class="nge-tprops__section">
                            <legend class="nge-form__label">{t(line.label)}</legend>
                            <span class="nge-form__inline">
                                <select
                                    class="nge-form__select"
                                    aria-label={t(
                                        target()?.of === 'rows' ? line.column : line.field,
                                    )}
                                    onChange={(e) => set(i(), { by: Number(e.currentTarget.value) })}
                                >
                                    <Show when={i() > 0}>
                                        <option value={NO_KEY} selected={lines()[i()]?.by === NO_KEY}>
                                            {t('(none)')}
                                        </option>
                                    </Show>
                                    <For each={choices()}>
                                        {({ by, name }) => (
                                            <option value={by} selected={lines()[i()]?.by === by}>
                                                {name}
                                            </option>
                                        )}
                                    </For>
                                </select>
                                <select
                                    class="nge-form__select"
                                    aria-label={t(line.kind)}
                                    value={lines()[i()]?.kind ?? 'Text'}
                                    disabled={lines()[i()]?.by === NO_KEY}
                                    onChange={(e) =>
                                        set(i(), { kind: e.currentTarget.value as TableSortKind })
                                    }
                                >
                                    <option value="Text">{t('Text')}</option>
                                    <option value="Number">{t('Number')}</option>
                                    <option value="Date">{t('Date')}</option>
                                </select>
                                <select
                                    class="nge-form__select"
                                    aria-label={t(line.order)}
                                    value={lines()[i()]?.descending ? 'desc' : 'asc'}
                                    disabled={lines()[i()]?.by === NO_KEY}
                                    onChange={(e) =>
                                        set(i(), { descending: e.currentTarget.value === 'desc' })
                                    }
                                >
                                    <option value="asc">{t('Ascending')}</option>
                                    <option value="desc">{t('Descending')}</option>
                                </select>
                            </span>
                        </fieldset>
                    )}
                </For>
                <Show when={target()?.of === 'paragraphs'}>
                    <span class="nge-form__inline">
                        <label class="nge-form__inline">
                            {t('Separate fields at')}
                            <select
                                class="nge-form__select"
                                value={separator()}
                                onChange={(e) =>
                                    separate(e.currentTarget.value as SeparatorKind)
                                }
                            >
                                <option value="TAB">{t('Tabs')}</option>
                                <option value="COMMA">{t('Commas')}</option>
                                <option value="OTHER">{t('Other')}</option>
                            </select>
                        </label>
                        <Show when={separator() === 'OTHER'}>
                            <input
                                class="nge-form__input"
                                type="text"
                                size="2"
                                maxLength={2}
                                aria-label={t('Other separator')}
                                value={other()}
                                onInput={(e) => void separateAt(e.currentTarget.value)}
                            />
                        </Show>
                    </span>
                </Show>
                <label class="nge-form__inline">
                    <input
                        type="checkbox"
                        checked={header()}
                        onChange={(e) => setHeader(e.currentTarget.checked)}
                    />
                    {t('My list has a header row')}
                </label>
                <Show when={answer.problem()}>
                    <div class="nge-tprops__error" role="alert">
                        {answer.problem()}
                    </div>
                </Show>
            </form>
        </Dialog>
    );
};
