/**
 * MarginsMenu — Word's Layout > Margins: Normal, Narrow, Moderate, Wide,
 * Office 2003 Default, then "Custom Margins" (the Page Setup dialog, which
 * the owner opens). A choice sets the four margins of every section the
 * selection touches, a caret's own (`Command::SetPageMargins`, issue #998);
 * nothing is checked while their margins differ. Word for the web has no
 * "Mirrored" entry here; mirrored margins are set in Page Setup (issue #610),
 * and the side margins of such a document are called Inside and Outside.
 */
import { createMemo, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron } from './icons';
import { t } from './language';
import { MarginsIcon } from './layoutIcons';
import {
    MARGIN_PRESETS,
    marginsFit,
    sameMargins,
    sectionMargins,
    sideLabel,
    type Margins,
} from './marginPresets';
import { measureLabel } from './measure';
import { differ, sectionWords } from './pageSetupModel';
import { protectionGate } from './protectionGate';
import './LayoutMenu.css';

export interface MarginsMenuProps {
    /** "Custom Margins" was chosen. */
    onCustom: () => void;
}

const inches = (pt: number) => measureLabel(pt, 'in');

export const MarginsMenu: Component<MarginsMenuProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setPageMarginsAtCaret');

    const section = createMemo(() =>
        state.editingStory() === undefined ? state.sectionGeometry() : undefined,
    );

    const isCurrent = (m: Margins) => {
        const g = section();
        return (
            g !== undefined &&
            !differ(g, 'MarginTop', 'MarginRight', 'MarginBottom', 'MarginLeft') &&
            sameMargins(sectionMargins(g), m)
        );
    };

    const choose = async (m: Margins) => {
        menu.close();
        await cmd.setPageMarginsAtCaret(m.top, m.right, m.bottom, m.left);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(
                    t('Set the margins of {sections}', { sections: sectionWords(section()) }),
                )}
                disabled={section() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <MarginsIcon
                    margins={{ top: 90, right: 90, bottom: 90, left: 90 }}
                    size={20}
                />
                <span class="nge-btn__word">{t('Margins')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? section() : undefined}>
                {(g) => (
                    <ul class="nge-menu" {...menu.list}>
                        <For each={MARGIN_PRESETS}>
                            {(p) => {
                                const m = p.margins;
                                const fits = () => marginsFit(g(), m);
                                const side = (s: 'left' | 'right') =>
                                    sideLabel(s, g()?.mirror_margins ?? false);
                                return (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={isCurrent(m)}
                                            class="nge-menu__item"
                                            type="button"
                                            disabled={!fits()}
                                            title={
                                                fits()
                                                    ? undefined
                                                    : t('These margins leave no room for text on this page')
                                            }
                                            onClick={() => void choose(m)}
                                        >
                                            <MarginsIcon margins={m} />
                                            <span class="nge-layout-menu__stack">
                                                <span class="nge-layout-menu__name">{t(p.label)}</span>
                                                {/* <bdi>: the inch mark stays behind its
                                                    number in a right-to-left host. */}
                                                <span class="nge-menu__hint nge-layout-menu__measures">
                                                    <span>{t('Top')}: <bdi>{inches(m.top)}</bdi></span>{' '}
                                                    <span>{t('Bottom')}: <bdi>{inches(m.bottom)}</bdi></span>{' '}
                                                    <span>{t(side('left'))}: <bdi>{inches(m.left)}</bdi></span>{' '}
                                                    <span>{t(side('right'))}: <bdi>{inches(m.right)}</bdi></span>
                                                </span>
                                            </span>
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
                                <MarginsIcon margins={{ top: 0, right: 0, bottom: 0, left: 0 }} />
                                <span class="nge-layout-menu__stack">
                                    <span class="nge-layout-menu__name">{t('Custom Margins')}</span>
                                    <span class="nge-menu__hint">
                                        {t('Define custom margins')}
                                    </span>
                                </span>
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
        </div>
    );
};
