/**
 * PageMenus — Layout > Orientation and Layout > Size (issue #863): the page of
 * the section containing the caret, in one step each
 * (`Command::SetPageSetup`).
 */
import { createMemo, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type PageOrientation } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron } from './icons';
import { PageIcon } from './layoutIcons';
import { sectionPage } from './marginPresets';
import { measureText } from './measure';
import { paperOf, PAPERS, type Paper } from './paperSizes';
import { protectionGate } from './protectionGate';

/** The caret's section, unless a header, a note or a text box is edited: a
 *  section command is refused there. */
function createSection() {
    const state = createEditorState();
    return createMemo(() =>
        state.editingStory() === undefined ? state.sectionGeometry() : undefined,
    );
}

const ORIENTATIONS: readonly PageOrientation[] = ['Portrait', 'Landscape'];

export const OrientationMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageSetupAtCaret');
    const section = createSection();

    const choose = async (orientation: PageOrientation) => {
        menu.close();
        await cmd.setPageSetupAtCaret({ orientation });
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title('Turn the pages of the section')}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <PageIcon landscape={section()?.orientation === 'Landscape'} size={20} />
                <span class="nge-btn__word">Orientation</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? section() : undefined}>
                {(g) => (
                    <ul class="nge-menu" {...menu.list}>
                        <For each={ORIENTATIONS}>
                            {(orientation) => (
                                <li role="none">
                                    <button
                                        role="menuitemradio"
                                        aria-checked={g().orientation === orientation}
                                        class="nge-menu__item"
                                        type="button"
                                        onClick={() => void choose(orientation)}
                                    >
                                        <PageIcon landscape={orientation === 'Landscape'} />
                                        {orientation}
                                    </button>
                                </li>
                            )}
                        </For>
                    </ul>
                )}
            </Show>
        </div>
    );
};

export interface PageSizeMenuProps {
    /** "More Paper Sizes" was chosen. */
    onCustom: () => void;
}

/** `8.5" x 11"`, isolated: the inch marks stay behind their numbers in a
 *  right-to-left host. */
const sides = (p: Paper) => `${measureText(p.width, 'in')}" × ${measureText(p.height, 'in')}"`;

export const PageSizeMenu: Component<PageSizeMenuProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageSetupAtCaret');
    const section = createSection();
    const current = createMemo(() => {
        const g = section();
        return g && paperOf(sectionPage(g));
    });

    const choose = async ({ width, height, ...paper }: Paper) => {
        menu.close();
        /* The page may be a hair off the sheet's nominal sides. */
        if (paper.id !== current()?.id) await cmd.setPageSetupAtCaret({ paper: { width, height } });
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title('Choose the paper of the section')}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <PageIcon measured size={20} />
                <span class="nge-btn__word">Size</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={PAPERS}>
                        {(p) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={current() === p}
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => void choose(p)}
                                >
                                    {p.label}
                                    <bdi class="nge-menu__aside">{sides(p)}</bdi>
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            onClick={() => {
                                menu.close();
                                props.onCustom();
                            }}
                        >
                            More Paper Sizes…
                        </button>
                    </li>
                </ul>
            </Show>
        </div>
    );
};
