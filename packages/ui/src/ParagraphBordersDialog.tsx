/**
 * ParagraphBordersDialog — the borders of the selected paragraphs (issue #41,
 * `ParagraphBorderEditor`).
 *
 * It opens on what the engine shows (`state.paragraphBorders()`, and
 * `paragraphBordersMixed()` for the edges the paragraphs do not have alike).
 * Apply sends the edges the user set and names them (issue #657): every other
 * edge stays exactly as each paragraph has it. An Apply without an edit sends
 * nothing.
 */
import { createEffect, createUniqueId, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createBorderDraft } from './borderDraft';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { t } from './language';
import { ParagraphBorderEditor } from './ParagraphBorderEditor';

export interface ParagraphBordersDialogProps {
    open: boolean;
    onClose: () => void;
}

export const ParagraphBordersDialog: Component<ParagraphBordersDialogProps> = (
    props,
) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const draft = createBorderDraft(
        () => props.open,
        state.paragraphBorders,
        state.paragraphBordersMixed,
    );
    const formId = createUniqueId();
    const answer = createAnswer(() => props.onClose());

    createEffect(() => {
        if (props.open) answer.say('');
    });

    const apply = () => {
        const edit = draft.edit();
        void answer.send(
            () => edit && cmd.setParagraphBorders(edit.borders, undefined, edit.edges),
        );
    };

    return (
        <Dialog
            open={props.open}
            title={t('Paragraph Borders')}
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
                        onPointerDown={answer.newPress}
                        onKeyDown={answer.newPress}
                    >
                        {t('Apply')}
                    </button>
                </>
            }
        >
            <form
                id={formId}
                class="nge-form"
                noValidate
                onKeyDown={answer.newPress}
                onSubmit={(e) => {
                    e.preventDefault();
                    apply();
                }}
            >
                <div class="nge-form__row nge-form__row--block">
                    <span class="nge-form__label">{t('Borders')}</span>
                    <ParagraphBorderEditor
                        value={draft.borders()}
                        mixed={draft.mixed()}
                        onChange={(next, edges) => {
                            answer.say('');
                            draft.change(next, edges);
                        }}
                        onRefused={answer.refuse}
                    />
                </div>
                {answer.problem() && (
                    <div class="nge-form__hint" role="alert" style={{ color: 'var(--nge-color-danger)' }}>
                        {answer.problem()}
                    </div>
                )}
            </form>
        </Dialog>
    );
};
