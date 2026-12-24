/**
 * NoteOptionsButton — References > Notes > "Note Options" (issue #1339): opens
 * how the footnotes and endnotes are numbered, from the text and from an open
 * note; its "Convert…" makes one kind of the other (issue #1340).
 */
import { createSignal, type Component } from 'solid-js';
import { createEditorState } from '@nge/core';
import { ConvertNotesDialog } from './ConvertNotesDialog';
import { Icon } from './icons';
import { t } from './language';
import { NoteOptionsDialog } from './NoteOptionsDialog';
import { protectionGate } from './protectionGate';

export const NoteOptionsButton: Component = () => {
    const state = createEditorState();
    const gate = protectionGate(state, 'setNoteNumbering', 'convertNotes');
    const [open, setOpen] = createSignal<'options' | 'convert'>();
    return (
        <>
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('How footnotes and endnotes are numbered'))}
                disabled={state.sectionGeometry() === undefined || gate.locked()}
                onClick={() => setOpen('options')}
            >
                <Icon name="settings" />
                <span class="nge-btn__word">{t('Note Options')}</span>
            </button>
            <NoteOptionsDialog
                open={open() === 'options'}
                onClose={() => setOpen(undefined)}
                onConvert={() => setOpen('convert')}
            />
            <ConvertNotesDialog
                open={open() === 'convert'}
                onClose={() => setOpen(undefined)}
            />
        </>
    );
};
