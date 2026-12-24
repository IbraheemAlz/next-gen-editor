/**
 * LinkButton — Insert > Link (issue #846). Mounts the link dialog, which
 * Ctrl/Cmd+K and the link card open too (`linkDialogFor`).
 */
import { createEffect, createMemo, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, useEngine } from '@nge/core';
import { Icon } from './icons';
import { t } from './language';
import { LinkDialog } from './LinkDialog';
import { linkDialogFor } from './linkDialogState';
import { protectionGate } from './protectionGate';

export const LinkButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const dialog = linkDialogFor(useEngine());
    const ready = createMemo(() => state.selection() !== undefined);
    const gate = protectionGate(state, 'setLink', 'removeLink');

    /* Ctrl+K in a protected document: the engine says why nothing opens. */
    createEffect(() => {
        if (!dialog.open() || !gate.locked()) return;
        dialog.hide();
        void cmd.setLink();
    });

    return (
        <>
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('Insert or edit a link (Ctrl+K)'))}
                disabled={!ready() || gate.locked()}
                onClick={() => dialog.show()}
            >
                <Icon name="link" />
                <span class="nge-btn__word">{t('Link')}</span>
            </button>
            <LinkDialog open={dialog.open() && !gate.locked()} onClose={() => dialog.hide()} />
        </>
    );
};
