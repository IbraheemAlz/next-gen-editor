/**
 * HorizontalLineButton — Word's horizontal line at the caret (issue #860,
 * `INSERT_HORIZONTAL_LINE`): full width, 1.5 pt, grey, in place of the
 * selection. It is an object of its text line: a click selects it, Delete
 * removes it.
 */
import type { Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

export const HorizontalLineButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'insertHorizontalLine');
    const ready = () => state.selection() !== undefined && !gate.locked();

    const insert = async () => {
        if (!ready()) return;
        await cmd.insertHorizontalLine();
        focusEditorInput();
    };

    return (
        <button
            class="nge-btn"
            type="button"
            aria-label={t('Horizontal line')}
            title={gate.title(t('Insert a horizontal line at the caret'))}
            disabled={!ready()}
            onClick={() => void insert()}
        >
            <Icon name="horizontal-line" />
            <span class="nge-btn__word">{t('Horizontal Line')}</span>
        </button>
    );
};
