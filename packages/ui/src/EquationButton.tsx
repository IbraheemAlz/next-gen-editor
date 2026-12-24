/**
 * EquationButton — Insert > Equation (issue #898), Alt+= : an empty equation at
 * the caret, or the selected words as one. The arrow beside it lists ready
 * equations. What is typed into an equation builds itself up (`(a+b)/c` and a
 * space); the Equation tab (`EquationTools`) has the structures.
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, withShortcut } from '@nge/core';
import { createMenu } from './createMenu';
import { drawnEquation, EQUATIONS } from './equationGallery';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './Equation.css';

export const EquationButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'insertEquation');
    const closed = () => state.selection() === undefined || gate.locked();

    const insert = (linear?: string): void => {
        menu.close({ restoreFocus: false });
        focusEditorInput();
        void cmd.insertEquation(linear);
    };

    return (
        <div class="nge-split">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Equation')}
                title={gate.title(withShortcut(t('Insert an equation'), 'equation'))}
                disabled={closed()}
                onClick={() => insert()}
            >
                <Icon name="equation" />
                <span class="nge-btn__word">{t('Equation')}</span>
            </button>
            <button
                class="nge-btn nge-split__arrow"
                type="button"
                aria-label={t('Ready equations')}
                title={gate.title(t('Insert a ready equation'))}
                disabled={closed()}
                {...menu.trigger}
            >
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu nge-equation__ready" {...menu.list}>
                    <For each={EQUATIONS}>
                        {(item) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item nge-equation__item"
                                    type="button"
                                    onClick={() => insert(item.linear)}
                                >
                                    <span class="nge-menu__hint">{t(item.name)}</span>
                                    {drawnEquation(item.look)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
