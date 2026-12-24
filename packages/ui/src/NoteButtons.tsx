/**
 * NoteButtons — footnote / endnote authoring (issue #80).
 *
 *   - Body mode: "Footnote" / "Endnote" dispatch
 *     `Command::InsertFootnote` / `Command::InsertEndnote` at the caret.
 *     The engine splices the reference, renumbers every later marker
 *     and ENTERS the new note, so typing lands in the note immediately
 *     (Word parity), from a table cell too (issue #131). Ctrl+Alt+F and
 *     Ctrl+Alt+D post the same two commands (issue #1380); where a button is
 *     closed, the engine refuses its key and the toast says why.
 *   - Note mode (`state.editingStory()?.area` is `'Footnote'` /
 *     `'Endnote'`): a "Close" button returns to the body right
 *     after the reference and shows it (`Command::GoToNote`, issue #133;
 *     Esc does the same). A click in the body text leaves the note too.
 *     Beside it "Convert to Endnote" / "Convert to Footnote" makes the open
 *     note one of the other kind (`Command::ConvertNotes`, issue #1340).
 *
 * Every path here is real engine behaviour — no "Engine pending" gate.
 * Inside a header/footer story both inserts are disabled (the engine's
 * story gate rejects them; notes cannot nest in another story).
 */
import { Show, createMemo, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, withShortcut } from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

export const NoteButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const ready = createMemo(() => state.selection() !== undefined);
    const story = () => state.editingStory();
    const noteArea = createMemo(() => {
        const area = story()?.area;
        return area === 'Footnote' || area === 'Endnote' ? area : undefined;
    });
    /* Issue #449 - INSERT_FOOTNOTE / INSERT_ENDNOTE are refused by every
       protection mode. */
    const gate = protectionGate(state, 'insertFootnote', 'insertEndnote');
    const canInsert = createMemo(() => ready() && story() === undefined && !gate.locked());
    const convertGate = protectionGate(state, 'convertNotes');

    const why = (): string | undefined => {
        const refusal = gate.refusal();
        if (refusal !== undefined) return refusal.title;
        if (story()?.area === 'TextBox') return t('Close the text box first');
        if (story() !== undefined) return t('Close the header or footer first');
        return undefined;
    };

    const insert = async (kind: 'Footnote' | 'Endnote') => {
        if (!canInsert()) return;
        if (kind === 'Footnote') await cmd.insertFootnote();
        else await cmd.insertEndnote();
        focusEditorInput();
    };

    const close = async () => {
        await cmd.goToNote();
        focusEditorInput();
    };

    const convert = async () => {
        await cmd.convertNotes('This');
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
                        title={
                            why() ?? withShortcut(t('Insert a footnote at the caret'), 'footnote')
                        }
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
                        title={
                            why() ?? withShortcut(t('Insert an endnote at the caret'), 'endnote')
                        }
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
                <>
                    <button
                        class="nge-btn"
                        type="button"
                        aria-label={t(
                            area() === 'Endnote'
                                ? 'Close endnote editing'
                                : 'Close footnote editing',
                        )}
                        title={t('Return to the reference in the text (Esc)')}
                        onClick={() => void close()}
                    >
                        <Icon name="close" />
                        <span class="nge-btn__word">
                            {t(area() === 'Endnote' ? 'Close Endnote' : 'Close Footnote')}
                        </span>
                    </button>
                    <button
                        class="nge-btn"
                        type="button"
                        title={convertGate.title(
                            t(
                                area() === 'Endnote'
                                    ? 'Make this endnote a footnote, with all that is in it'
                                    : 'Make this footnote an endnote, with all that is in it',
                            ),
                        )}
                        disabled={convertGate.locked()}
                        onClick={() => void convert()}
                    >
                        <Icon name={area() === 'Endnote' ? 'footnote' : 'endnote'} />
                        <span class="nge-btn__word">
                            {t(area() === 'Endnote' ? 'Convert to Footnote' : 'Convert to Endnote')}
                        </span>
                    </button>
                </>
            )}
        </Show>
    );
};
