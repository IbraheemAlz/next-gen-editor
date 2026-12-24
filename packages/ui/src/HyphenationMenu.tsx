/**
 * HyphenationMenu — Word's Layout > Hyphenation (issue #1215): None or
 * Automatic, one setting of the whole document (`w:autoHyphenation`), never
 * recorded as a change. A paragraph of its own is left out in the Paragraph
 * dialog ("Don't hyphenate").
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

const CHOICES = [
    {
        on: false,
        label: 'None',
        what: 'A word that does not fit goes to the next line whole',
    },
    {
        on: true,
        label: 'Automatic',
        /* What `text_pipeline::Hyphenator` has patterns for. */
        what: 'Words in American English are divided at the end of a line. Arabic is never divided, and other languages are not yet.',
    },
] as const;

export const HyphenationMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setAutoHyphenation');
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('Hyphenation: divide long words at the end of a line'))}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="hyphenation" />
                <span class="nge-btn__word">{t('Hyphenation')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={CHOICES}>
                        {({ on, label, what }) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={state.autoHyphenation() === on}
                                    title={t(what)}
                                    data-nge-command="SET_AUTO_HYPHENATION"
                                    onClick={() => {
                                        menu.close();
                                        void cmd.setAutoHyphenation(on);
                                    }}
                                >
                                    {t(label)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
