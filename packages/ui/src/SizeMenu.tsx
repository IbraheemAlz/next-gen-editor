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
import { Chevron, Icon } from './icons';
import { t } from './language';
import { marginsFit, sectionMargins } from './marginPresets';
import { differ, sectionWords } from './pageSetupModel';
import { laid, PAGE_SIZES, pageSizeOf, paperLabel, type Paper } from './pageSizes';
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
    const current = () => {
        const g = section();
        return g && !differ(g, 'PaperSize')
            ? pageSizeOf({ width: g.width_pt, height: g.height_pt })
            : undefined;
    };

    const choose = async (paper: Paper) => {
        menu.close();
        await cmd.setPageSetupAtCaret({ paper });
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(
                    t('Choose the paper size of {sections}', {
                        sections: sectionWords(section()),
                    }),
                )}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="page-size" />
                <span class="nge-btn__word">{t('Size')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? section() : undefined}>
                {(g) => (
                    <ul class="nge-menu" {...menu.list}>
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
                                            class="nge-menu__item"
                                            type="button"
                                            disabled={!fits()}
                                            title={
                                                fits()
                                                    ? undefined
                                                    : t('The margins leave no room for text on this page')
                                            }
                                            onClick={() => void choose(paper)}
                                        >
                                            <span class="nge-layout-menu__name">{label}</span>
                                            {/* <bdi>: the inch marks stay behind their
                                                numbers in a right-to-left host. */}
                                            <bdi class="nge-menu__aside">{paperLabel(paper)}</bdi>
                                        </button>
                                    </li>
                                );
                            }}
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
                                {t('More Paper Sizes...')}
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
        </div>
    );
};
