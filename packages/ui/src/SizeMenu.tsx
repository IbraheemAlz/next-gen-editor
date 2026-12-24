/**
 * SizeMenu — Word's Layout > Size: the paper of the sections the selection
 * touches (issue #998; `Command::SetPageSetup`), then "More Paper Sizes" (the
 * Page Setup dialog, which the owner opens). A page keeps the way it lies and
 * its margins. The list is Word's usual one; Word for the web's own is not
 * measured.
 */
import { createMemo, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createMenu } from './createMenu';
import { PageIcon } from './layoutIcons';
import { marginsFit, sectionMargins } from './marginPresets';
import { differ, sectionWords } from './pageSetupModel';
import { laid, LETTER, PAGE_SIZES, pageSizeOf, paperLabel, type Paper } from './pageSizes';
import { protectionGate } from './protectionGate';
import './LayoutMenu.css';

export interface SizeMenuProps {
    /** "More Paper Sizes" was chosen. */
    onCustom: () => void;
}

export const SizeMenu: Component<SizeMenuProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageSetupAtCaret');

    const section = createMemo(() =>
        state.editingStory() === undefined ? state.sectionGeometry() : undefined,
    );
    const page = (): Paper | undefined => {
        const g = section();
        return g && { width: g.width_pt, height: g.height_pt };
    };
    const current = () => {
        const p = differ(section(), 'PaperSize') ? undefined : page();
        return p && pageSizeOf(p);
    };

    const choose = async (paper: Paper) => {
        menu.close();
        await cmd.setPageSetupAtCaret({ paper });
    };

    return (
        <div class="nge-layout-menu">
            <button
                class="nge-btn nge-layout__btn"
                type="button"
                title={gate.title(`Choose the paper size of ${sectionWords(section())}`)}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <PageIcon page={page() ?? LETTER} size={16} />
                <span class="nge-layout__label">Size</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open() ? section() : undefined}>
                {(g) => (
                    <ul class="nge-layout-menu__list" {...menu.list}>
                        <For each={PAGE_SIZES}>
                            {({ id, label, paper }) => {
                                const fits = () =>
                                    marginsFit(
                                        g(),
                                        sectionMargins(g()),
                                        laid(paper, g().orientation),
                                    );
                                return (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={current() === id}
                                            class="nge-layout-menu__item nge-layout-menu__item--icon"
                                            type="button"
                                            disabled={!fits()}
                                            title={
                                                fits()
                                                    ? undefined
                                                    : 'The margins leave no room for text on this page'
                                            }
                                            onClick={() => void choose(paper)}
                                        >
                                            <PageIcon page={laid(paper, g().orientation)} />
                                            <span class="nge-layout-menu__stack">
                                                <span class="nge-layout-menu__name">{label}</span>
                                                <span class="nge-layout-menu__aside">
                                                    <bdi>{paperLabel(paper)}</bdi>
                                                </span>
                                            </span>
                                        </button>
                                    </li>
                                );
                            }}
                        </For>
                        <li role="separator" class="nge-layout-menu__sep" />
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                onClick={() => {
                                    menu.close();
                                    props.onCustom();
                                }}
                            >
                                <span>More Paper Sizes...</span>
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
        </div>
    );
};
