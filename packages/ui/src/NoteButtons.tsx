/**
 * NoteButtons — footnote / endnote authoring (issue #80).
 *
 *   - Body mode: "Footnote" / "Endnote" dispatch
 *     `Command::InsertFootnote` / `Command::InsertEndnote` at the caret.
 *     The engine splices the reference, renumbers every later marker
 *     and ENTERS the new note, so typing lands in the note immediately
 *     (Word parity). Disabled inside table cells — the engine rejects
 *     them (notes inside tables are out of scope for #80).
 *   - Note mode (`state.editingStory()?.area` is `'Footnote'` /
 *     `'Endnote'`): a single "Close" button returns to the body right
 *     after the reference (`Command::ExitHeaderFooter`; Esc and a click
 *     in the body text do the same).
 *
 * Every path here is real engine behaviour — no "Engine pending" gate.
 * Inside a header/footer story both inserts are disabled (the engine's
 * story gate rejects them; notes cannot nest in another story).
 */
import { Show, createMemo, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

export const NoteButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const ready = createMemo(() => state.selection() !== undefined);
    const inCell = createMemo(() => state.cellProperties() !== undefined);
    const story = () => state.editingStory();
    const noteArea = createMemo(() => {
        const area = story()?.area;
        return area === 'Footnote' || area === 'Endnote' ? area : undefined;
    });
    /* Issue #449 - INSERT_FOOTNOTE / INSERT_ENDNOTE are refused by every
       protection mode. */
    const gate = protectionGate(state, 'insertFootnote', 'insertEndnote');
    const canInsert = createMemo(
        () => ready() && !inCell() && story() === undefined && !gate.locked(),
    );

    const why = (): string | undefined => {
        const refusal = gate.refusal();
        if (refusal !== undefined) return refusal.title;
        if (story()?.area === 'TextBox') return t('Close the text box first');
        if (story() !== undefined) return t('Close the header or footer first');
        if (inCell()) return t('Notes inside table cells aren’t supported yet');
        return undefined;
    };

    const insert = async (kind: 'Footnote' | 'Endnote') => {
        if (!canInsert()) return;
        if (kind === 'Footnote') await cmd.insertFootnote();
        else await cmd.insertEndnote();
        focusEditorInput();
    };

    const close = async () => {
        await cmd.exitHeaderFooter();
        focusEditorInput();
    };

    return (
        <Show
            when={noteArea()}
            fallback={
                <>
                    <button
                        class="nge-btn"
                        type="button"
                        aria-label={t('Insert footnote')}
                        title={why() ?? t('Insert a footnote at the caret')}
                        disabled={!canInsert()}
                        onClick={() => void insert('Footnote')}
                    >
                        <Icon name="footnote" />
                        <span class="nge-btn__word">{t('Footnote')}</span>
                    </button>
                    <button
                        class="nge-btn"
                        type="button"
                        aria-label={t('Insert endnote')}
                        title={why() ?? t('Insert an endnote at the caret')}
                        disabled={!canInsert()}
                        onClick={() => void insert('Endnote')}
                    >
                        <Icon name="endnote" />
                        <span class="nge-btn__word">{t('Endnote')}</span>
                    </button>
                </>
            }
        >
            {(area) => (
                <button
                    class="nge-btn"
                    type="button"
                    aria-label={t(
                        area() === 'Endnote' ? 'Close endnote editing' : 'Close footnote editing',
                    )}
                    title={t('Return to the document body (Esc)')}
                    onClick={() => void close()}
                >
                    <Icon name="close" />
                    <span class="nge-btn__word">
                        {t(area() === 'Endnote' ? 'Close Endnote' : 'Close Footnote')}
                    </span>
                </button>
            )}
        </Show>
    );
};
