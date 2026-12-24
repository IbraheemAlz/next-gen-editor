/**
 * HistoryButtons — Undo and Redo, beside File on every tab of the ribbon.
 *
 * The engine says with every reply whether there is a step to undo or redo.
 */
import { type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { Icon } from './icons';
import { t } from './language';
import './HistoryButtons.css';

export const HistoryButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    return (
        <div class="nge-hist" role="group" aria-label={t('History')}>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Undo')}
                title={t('Undo (Ctrl+Z)')}
                disabled={!state.canUndo()}
                data-nge-command="UNDO"
                onClick={() => void cmd.undo()}
            >
                <Icon name="undo" />
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Redo')}
                title={t('Redo (Ctrl+Y)')}
                disabled={!state.canRedo()}
                data-nge-command="REDO"
                onClick={() => void cmd.redo()}
            >
                <Icon name="redo" />
            </button>
        </div>
    );
};
