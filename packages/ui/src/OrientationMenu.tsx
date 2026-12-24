/**
 * OrientationMenu — Word's Layout > Orientation: Portrait or Landscape for
 * the sections the selection touches (`Command::SetPageOrientation`). The
 * margins turn with the page (issue #974); nothing is checked while the
 * selected sections lie differently (issue #998).
 */
import { createMemo, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type PageOrientation } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { PageIcon } from './layoutIcons';
import { differ, sectionWords } from './pageSetupModel';
import { laid, LETTER } from './pageSizes';
import { protectionGate } from './protectionGate';

const ORIENTATIONS: readonly PageOrientation[] = ['Portrait', 'Landscape'];

export const OrientationMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageOrientationAtCaret');

    const section = createMemo(() =>
        state.editingStory() === undefined ? state.sectionGeometry() : undefined,
    );
    const current = () => {
        const g = section();
        return differ(g, 'Orientation') ? undefined : g?.orientation;
    };

    const choose = async (orientation: PageOrientation) => {
        menu.close();
        await cmd.setPageOrientationAtCaret(orientation);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(
                    t('Turn the page of {sections}', { sections: sectionWords(section()) }),
                )}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="orientation" />
                <span class="nge-btn__word">{t('Orientation')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() && section()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={ORIENTATIONS}>
                        {(o) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={current() === o}
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => void choose(o)}
                                >
                                    <PageIcon page={laid(LETTER, o)} />
                                    <span>{t(o)}</span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
