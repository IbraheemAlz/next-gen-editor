/**
 * ConvertNotesDialog — Word's "Convert Notes" (issue #1340): all footnotes
 * become endnotes, all endnotes footnotes, or the two change places, in ONE
 * `Command::ConvertNotes`. Opened from the options of the notes; one note alone
 * has its row in the page menu and its button beside "Close".
 */
import { createEffect, createSignal, createUniqueId, Index, on, type Component } from 'solid-js';
import { createEditorCommands } from '@nge/core';
import { Dialog } from './Dialog';
import { createAnswer, createQuestion } from './dialogAnswer';
import { focusEditorInput } from './focus';
import { t } from './language';
import {
    NO_NOTES,
    noteConversions,
    noteCounts,
    type NoteConversion,
    type NoteCounts,
} from './noteOptionsModel';
import './OptionsForm.css';

/** What there is to convert, asked whenever `open` turns true; `known` until
 *  that is answered. */
export function createNoteCounts(open: () => boolean, known: () => NoteCounts = () => NO_NOTES) {
    const cmd = createEditorCommands();
    const [told, tell] = createSignal<NoteCounts>();
    const answered = createQuestion(open, async () => {
        const evt = await cmd.getReferenceTargets();
        tell(evt.type === 'REFERENCE_TARGETS' ? noteCounts(evt.targets) : NO_NOTES);
    });
    createEffect(on(open, (is) => !is && tell(undefined)));
    return { has: () => told() ?? known(), answered };
}

export interface ConvertNotesDialogProps {
    open: boolean;
    onClose: () => void;
    /** What there is, from the dialog that opens this one: with nothing to
     *  choose the keys would go to "Cancel", and Enter closed it unasked. */
    known: NoteCounts;
}

export const ConvertNotesDialog: Component<ConvertNotesDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const id = createUniqueId();
    const { has, answered } = createNoteCounts(
        () => props.open,
        () => props.known,
    );
    const [chosen, choose] = createSignal<NoteConversion['id']>();
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const answer = createAnswer(close);
    createEffect(
        on(
            () => props.open,
            () => {
                choose(undefined);
                answer.say('');
            },
        ),
    );

    const ways = () => noteConversions(has());
    /** The user's choice, else the first one there are notes for. */
    const way = () => {
        const possible = ways().filter((w) => w.possible);
        return (possible.find((w) => w.id === chosen()) ?? possible[0])?.id;
    };
    const apply = async () => {
        await answered();
        const which = way();
        return which && cmd.convertNotes(which);
    };

    return (
        <Dialog
            open={props.open}
            title={t('Convert Notes')}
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
                        data-nge-command="CONVERT_NOTES"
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
                <div class="nge-options__group" role="radiogroup" aria-label={t('Convert Notes')}>
                    {/* The rows stay when the answer comes: one has the keys. */}
                    <Index each={ways()}>
                        {(w) => (
                            <label class="nge-options__check">
                                <input
                                    type="radio"
                                    name={`${id}-way`}
                                    checked={way() === w().id}
                                    disabled={!w().possible}
                                    onChange={() => choose(w().id)}
                                />
                                <span>{t(w().label)}</span>
                            </label>
                        )}
                    </Index>
                </div>
                <p class="nge-form__message" role="alert">
                    <bdi>{answer.problem()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
