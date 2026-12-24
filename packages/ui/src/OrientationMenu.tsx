/**
 * OrientationMenu — Word's Layout > Orientation: Portrait or Landscape for
 * the sections the selection touches (`Command::SetPageOrientation`). The
 * margins turn with the page (issue #974); nothing is checked while the
 * selected sections lie differently (issue #998).
 */
import { createMemo, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type PageOrientation } from '@nge/core';
import { createMenu } from './createMenu';
import { PageIcon } from './layoutIcons';
import { differ, sectionWords } from './pageSetupModel';
import { laid, LETTER } from './pageSizes';
import { protectionGate } from './protectionGate';
import './LayoutMenu.css';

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
        <div class="nge-layout-menu">
            <button
                class="nge-btn nge-layout__btn"
                type="button"
                title={gate.title(`Turn the page of ${sectionWords(section())}`)}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <PageIcon page={laid(LETTER, current() ?? 'Portrait')} size={16} />
                <span class="nge-layout__label">Orientation</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open() && section()}>
                <ul class="nge-layout-menu__list nge-layout-menu__list--narrow" {...menu.list}>
                    <For each={ORIENTATIONS}>
                        {(o) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={current() === o}
                                    class="nge-layout-menu__item nge-layout-menu__item--icon"
                                    type="button"
                                    onClick={() => void choose(o)}
                                >
                                    <PageIcon page={laid(LETTER, o)} />
                                    <span>{o}</span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
