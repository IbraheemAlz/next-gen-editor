/**
 * HeadingNumbersMenu — numbers for the headings (issue #1224): `1`, `1.1`,
 * `1.1.1`, with "Chapter" in front of the first level's, or none. It is the
 * heading STYLES that get them (`Command::SetHeadingNumbers`), so a heading
 * made later has its number at once, wherever the caret is now. One undo step.
 */
import { For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type HeadingNumbers } from '@nge/core';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { headingChoices, shows } from './headingNumbers';
import { Chevron, Icon, Tick } from './icons';
import { t } from './language';
import { languageOf } from './listFormats';
import { protectionGate } from './protectionGate';
import { shownNumbering } from './shownNumbering';
import './HeadingNumbersMenu.css';

export const HeadingNumbersMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setHeadingNumbers');
    const numbering = shownNumbering(menu);
    const shown = () => numbering()?.headings;

    const pick = async (numbers: HeadingNumbers | undefined) => {
        menu.close();
        await cmd.setHeadingNumbers(numbers);
        focusEditorInput();
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Numbered headings')}
                title={gate.title(
                    t('Numbered headings: a number in front of every Heading 1, Heading 2, …'),
                )}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="heading-numbers" />
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <li role="none">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitemradio"
                            aria-checked={shown()?.type === 'OFF'}
                            data-nge-command="SET_HEADING_NUMBERS"
                            onClick={() => void pick(undefined)}
                        >
                            <Tick on={shown()?.type === 'OFF'} />
                            <span>{t('None')}</span>
                        </button>
                    </li>
                    <For each={headingChoices(state.paragraphDirection() === 'Rtl')}>
                        {(choice) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={shows(shown(), choice.numbers)}
                                    aria-label={choice.markers.join(t(', '))}
                                    lang={languageOf(choice.markers)}
                                    onClick={() => void pick(choice.numbers)}
                                >
                                    <Tick on={shows(shown(), choice.numbers)} />
                                    <span class="nge-heading-numbers" dir="auto">
                                        <For each={choice.markers}>
                                            {(marker) => <bdi>{marker}</bdi>}
                                        </For>
                                    </span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
