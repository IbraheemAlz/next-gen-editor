/**
 * ListButtons — Bullet + Numbered list toggle group.
 *
 * Sprint 13 (#12) — wired through the real engine path. Each
 * Bullet / Number / Remove dispatch goes to `Command::ToggleList`;
 * the engine continues an adjacent list of the same kind or starts a
 * new one over the stock definition (issue #689, Word's rule), and a
 * toggle that changes nothing takes no undo step (#690). Markers are
 * recomputed document-wide after every toggle so visible bullets /
 * numbers refresh immediately.
 *
 * Issue #744 — the ▾ beside Number opens "Numbering options" (the shared
 * menu primitive, #682): Word's "Restart at 1" and "Continue numbering"
 * on the caret's list item (`Command::SetListNumbering`), enabled only
 * while the caret is in a list.
 */
import { Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withShortcut,
    type ListNumbering,
} from '@nge/core';
import { createMenu } from './createMenu';
import { protectionGate } from './protectionGate';
import './ListButtons.css';

export const ListButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const ready = () => state.selection() !== undefined;
    /* Issue #449 - TOGGLE_LIST is refused by every protection mode. */
    const gate = protectionGate(state, 'toggleList');

    const removeList = async () => {
        await cmd.toggleList('Off');
    };

    const bulletOn = async () => {
        await cmd.toggleList('Bullet');
    };

    const numberOn = async () => {
        await cmd.toggleList('Number');
    };

    /* Issue #744 - Restart at 1 / Continue numbering. */
    const menu = createMenu();
    const numberingGate = protectionGate(state, 'setListNumbering');
    const inList = () => state.listIlvl() !== undefined;
    const numbering = async (mode: ListNumbering) => {
        menu.close();
        await cmd.setListNumbering(mode);
    };

    return (
        <div class="nge-lists" role="group" aria-label="List">
            <button
                class="nge-btn nge-lists__btn"
                type="button"
                aria-label="Bulleted list"
                title={gate.title(withShortcut('Bulleted list', 'bullet-list'))}
                disabled={!ready() || gate.locked()}
                onClick={() => void bulletOn()}
            >
                <span class="nge-lists__icon" aria-hidden="true">•≡</span>
                <span>Bullet</span>
            </button>
            <button
                class="nge-btn nge-lists__btn"
                type="button"
                aria-label="Numbered list"
                title={gate.title(withShortcut('Numbered list', 'numbered-list'))}
                disabled={!ready() || gate.locked()}
                onClick={() => void numberOn()}
            >
                <span class="nge-lists__icon" aria-hidden="true">1≡</span>
                <span>Number</span>
            </button>
            <div class="nge-lists__numbering">
                <button
                    class="nge-btn nge-lists__chevron"
                    type="button"
                    aria-label="Numbering options"
                    title={numberingGate.title('Numbering options')}
                    disabled={!ready() || numberingGate.locked()}
                    {...menu.trigger}
                >
                    ▾
                </button>
                <Show when={menu.open()}>
                    <ul class="nge-lists__menu" {...menu.list}>
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-lists__item"
                                type="button"
                                disabled={!inList()}
                                title={inList() ? 'Start this list again at 1' : 'Place the caret in a list item'}
                                onClick={() => void numbering('Restart')}
                            >
                                Restart at 1
                            </button>
                        </li>
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-lists__item"
                                type="button"
                                disabled={!inList()}
                                title={
                                    inList()
                                        ? 'Continue the numbering of the previous list'
                                        : 'Place the caret in a list item'
                                }
                                onClick={() => void numbering('Continue')}
                            >
                                Continue numbering
                            </button>
                        </li>
                    </ul>
                </Show>
            </div>
            <button
                class="nge-btn nge-lists__btn"
                type="button"
                aria-label="Remove list"
                title={gate.title('Remove list membership from selected paragraphs')}
                disabled={!ready() || gate.locked()}
                onClick={() => void removeList()}
            >
                <span class="nge-lists__icon" aria-hidden="true">⌫≡</span>
                <span>Remove</span>
            </button>
        </div>
    );
};
