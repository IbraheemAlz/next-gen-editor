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
import { createEffect, createSignal, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createBorderDraft } from './borderDraft';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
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
    const [error, setError] = createSignal<string | null>(null);

    createEffect(() => {
        if (props.open) setError(null);
    });

    const apply = async () => {
        const edit = draft.edit();
        try {
            if (edit) {
                const evt = await cmd.setParagraphBorders(edit.borders, undefined, edit.edges);
                if (evt.type === 'ERROR') {
                    setError(refusalText(evt));
                    return;
                }
            }
            props.onClose();
        } catch (e) {
            setError(String(e));
        }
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
                        type="button"
                        onClick={() => void apply()}
                    >
                        {t('Apply')}
                    </button>
                </>
            }
        >
            <form class="nge-form" onSubmit={(e) => e.preventDefault()}>
                <div class="nge-form__row nge-form__row--block">
                    <span class="nge-form__label">{t('Borders')}</span>
                    <ParagraphBorderEditor
                        value={draft.borders()}
                        mixed={draft.mixed()}
                        onChange={draft.change}
                    />
                </div>
                {error() && (
                    <div class="nge-form__hint" role="alert" style={{ color: 'var(--nge-color-danger)' }}>
                        {error()}
                    </div>
                )}
            </form>
        </Dialog>
    );
};
