/**
 * NoteOptionsDialog — how the footnotes or the endnotes are numbered (issue
 * #1339), after Word's "Footnote and Endnote": the format, the first number,
 * where the count begins anew. A draft until OK, which gives the sections of
 * the selection, or the whole document, what it shows in ONE
 * `Command::SetNoteNumbering`.
 */
import { createEffect, createSignal, createUniqueId, For, on, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BridgeSectionGeometry,
    type PageSetupScope,
} from '@nge/core';
import { createNoteCounts } from './ConvertNotesDialog';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { focusEditorInput } from './focus';
import { t } from './language';
import {
    NOTE_SORTS,
    noteFormats,
    noteNumbering,
    noteOptionsDraft,
    noteRestarts,
    sameNumbering,
    START_AT,
    withRestart,
    type NoteCounts,
    type NoteOptionsDraft,
} from './noteOptionsModel';
import './OptionsForm.css';

export interface NoteOptionsDialogProps {
    open: boolean;
    onClose: () => void;
    /** "Convert…": the dialog that does it takes the place of this one and
     *  begins with the notes that this one found. */
    onConvert: (has: NoteCounts) => void;
}

export const NoteOptionsDialog: Component<NoteOptionsDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    /* The section as the dialog opens; later selection events must not take
       the user's draft away. */
    const [section, setSection] = createSignal<BridgeSectionGeometry>();
    const [draft, setDraft] = createSignal<NoteOptionsDraft>(
        noteOptionsDraft(undefined, 'Footnotes'),
    );
    const [applyTo, setApplyTo] = createSignal<PageSetupScope>('Selection');
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const answer = createAnswer(close);
    const { has } = createNoteCounts(() => props.open);
    const canConvert = () => has().Footnotes + has().Endnotes > 0;

    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                const g = state.sectionGeometry();
                const inEndnote = state.editingStory()?.area === 'Endnote';
                setSection(g);
                setDraft(noteOptionsDraft(g, inEndnote ? 'Endnotes' : 'Footnotes'));
                setApplyTo('Selection');
                answer.say('');
            },
        ),
    );

    const sections = () => section()?.section_count ?? 1;
    const selected = () => section()?.selected_sections ?? 1;
    const show = (next: NoteOptionsDraft) => {
        setDraft(next);
        answer.say('');
    };
    const apply = () => {
        /* Sections that differ stay as they are until something is changed. */
        const opened = noteOptionsDraft(section(), draft().notes);
        if (applyTo() === 'Selection' && sameNumbering(draft(), opened)) return undefined;
        const wanted = noteNumbering(draft(), section());
        if ('refusal' in wanted) {
            answer.say(wanted.refusal);
            return false;
        }
        const whole = sections() === 1 || applyTo() === 'WholeDocument';
        return cmd.setNoteNumbering(draft().notes, wanted.numbering, whole);
    };

    return (
        <Dialog
            open={props.open}
            title={t('Footnote and Endnote Options')}
            onClose={close}
            size="sm"
            footer={
                <>
                    <button
                        class="nge-btn nge-options__aside"
                        type="button"
                        title={t(
                            canConvert()
                                ? 'Make endnotes of footnotes, or footnotes of endnotes'
                                : 'There are no notes in this document',
                        )}
                        disabled={!canConvert()}
                        onClick={() => props.onConvert(has())}
                    >
                        {t('Convert…')}
                    </button>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        data-nge-command="SET_NOTE_NUMBERING"
                        disabled={answer.busy()}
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
                    void answer.send(apply);
                }}
            >
                <div class="nge-options__grid nge-options__grid--names">
                    <div class="nge-options__group" role="radiogroup" aria-label={t('Notes')}>
                        <For each={NOTE_SORTS}>
                            {(notes) => (
                                <label class="nge-options__check">
                                    <input
                                        type="radio"
                                        name={`${id}-notes`}
                                        checked={draft().notes === notes}
                                        onChange={() => show(noteOptionsDraft(section(), notes))}
                                    />
                                    <span>{t(notes)}</span>
                                </label>
                            )}
                        </For>
                    </div>
                    <label class="nge-form__label" for={`${id}-format`}>
                        {t('Number format')}
                    </label>
                    <select
                        id={`${id}-format`}
                        class="nge-form__input"
                        onChange={(e) => show({ ...draft(), format: e.currentTarget.value })}
                    >
                        <For
                            each={noteFormats(
                                section(),
                                draft().notes,
                                state.paragraphDirection() === 'Rtl',
                            )}
                        >
                            {(f) => (
                                <option value={f.id} selected={draft().format === f.id}>
                                    {t(f.label)}
                                </option>
                            )}
                        </For>
                    </select>
                    <label class="nge-form__label" for={`${id}-start`}>
                        {t('Start at')}
                    </label>
                    <input
                        id={`${id}-start`}
                        class="nge-form__input"
                        type="number"
                        min={START_AT.min}
                        max={START_AT.max}
                        step={1}
                        disabled={draft().restart !== 'Continuous'}
                        value={draft().start}
                        onInput={(e) => show({ ...draft(), start: e.currentTarget.value })}
                    />
                    <div
                        class="nge-options__group"
                        role="radiogroup"
                        aria-labelledby={`${id}-restart`}
                    >
                        <div class="nge-form__sublabel" id={`${id}-restart`}>
                            {t('Numbering')}
                        </div>
                        <For each={noteRestarts(draft().notes)}>
                            {(r) => (
                                <label class="nge-options__check">
                                    <input
                                        type="radio"
                                        name={`${id}-restart`}
                                        checked={draft().restart === r.id}
                                        onChange={() => show(withRestart(draft(), r.id, section()))}
                                    />
                                    <span>{t(r.option)}</span>
                                </label>
                            )}
                        </For>
                    </div>
                    <Show when={sections() > 1}>
                        <label class="nge-form__label" for={`${id}-apply-to`}>
                            {t('Apply to')}
                        </label>
                        <select
                            id={`${id}-apply-to`}
                            class="nge-form__input"
                            value={applyTo()}
                            onChange={(e) => {
                                setApplyTo(e.currentTarget.value as PageSetupScope);
                                answer.say('');
                            }}
                        >
                            <option value="Selection">
                                {t(selected() > 1 ? 'Selected sections' : 'This section')}
                            </option>
                            <option value="WholeDocument">{t('Whole document')}</option>
                        </select>
                    </Show>
                </div>
                <p class="nge-form__message" role="alert">
                    <bdi>{answer.problem()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
