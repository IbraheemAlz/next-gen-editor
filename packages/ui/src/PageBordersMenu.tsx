/**
 * PageBordersMenu — Word's Layout > Page Borders (issue #865): the sides,
 * a shadow (issue #1170), the weight, style and colour of the line, the pages
 * that have it, and "Remove Page Border" (`Command::SetPageBorders`).
 *
 * Every choice is one command and shows on the page at once: a shadow, a
 * weight, a style, a colour or a choice of pages on a page without a border
 * draws the box with it. What is checked is read back from the engine. The
 * sides are the page's own, so the buttons do not mirror in a right-to-left
 * document.
 *
 * The borders belong to the section ("This section": every one the selection
 * touches, issue #998); with Track Changes on the change is recorded with it
 * (issue #967).
 */
import { createMemo, For, Show, type Component, type JSX } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type PageBorderPages,
    type PageBordersPatch,
} from '@nge/core';
import { createMenu, type MenuController } from './createMenu';
import { Chevron } from './icons';
import { t } from './language';
import { PageBordersIcon } from './layoutIcons';
import { measureLabel } from './measure';
import {
    AUTOMATIC,
    BORDER_COLORS,
    BORDER_STYLES,
    BORDER_WEIGHTS,
    borderColor,
    BOX,
    isBox,
    NO_SIDES,
    PAGE_SIDES,
    pageBorderView,
    pageChoices,
} from './pageBordersModel';
import { protectionGate } from './protectionGate';
import './LayoutMenu.css';

/** A sample of the line a choice draws. */
const LineSample: Component<{ style: string; pt: number }> = (props) => (
    <span
        class="nge-layout-menu__line"
        aria-hidden="true"
        style={{ 'border-block-start': `${props.pt}pt ${props.style.toLowerCase()}` }}
    />
);

/** An item that opens a list of its own. */
const Submenu: Component<{ label: string; menu: MenuController; children: JSX.Element }> = (
    props,
) => (
    <li role="none" class="nge-menu__anchor">
        <button
            role="menuitem"
            class="nge-menu__item"
            type="button"
            {...props.menu.trigger}
        >
            <span>{props.label}</span>
            <span class="nge-menu__more" aria-hidden="true" />
        </button>
        <Show when={props.menu.open()}>
            <ul class="nge-menu nge-menu--sub" {...props.menu.list}>
                {props.children}
            </ul>
        </Show>
    </li>
);

export const PageBordersMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const weights = createMenu({ parent: menu });
    const styles = createMenu({ parent: menu });
    const colors = createMenu({ parent: menu });
    const gate = protectionGate(state, 'setPageBorders');

    /* A section command needs a caret, and is refused while a header, a
       note or a text box is edited. */
    const section = createMemo(() =>
        state.editingStory() === undefined ? state.sectionGeometry() : undefined,
    );
    const view = createMemo(() => {
        const g = section();
        return g && pageBorderView(g);
    });

    const send = async (patch: PageBordersPatch, pages?: PageBorderPages) => {
        const now = view();
        menu.close();
        if (now) await cmd.setPageBorders(patch, pages ?? now.pages);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('Page Borders: draw a border around the page'))}
                disabled={view() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <PageBordersIcon sides={BOX} size={20} />
                <span class="nge-btn__word">{t('Page Borders')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? view() : undefined}>
                {(v) => (
                    <ul class="nge-menu" {...menu.list}>
                        <li role="none">
                            <div class="nge-layout-menu__row" role="group" aria-label={t('Sides')}>
                                <button
                                    role="menuitemcheckbox"
                                    aria-checked={isBox(v().sides)}
                                    class="nge-layout-menu__tile"
                                    type="button"
                                    aria-label={t('Box')}
                                    title={t('Box')}
                                    onClick={() =>
                                        void send({ sides: isBox(v().sides) ? NO_SIDES : BOX })
                                    }
                                >
                                    <PageBordersIcon sides={BOX} />
                                </button>
                                <button
                                    role="menuitemcheckbox"
                                    aria-checked={v().shadow}
                                    class="nge-layout-menu__tile"
                                    type="button"
                                    aria-label={t('Shadow')}
                                    title={t('Shadow')}
                                    onClick={() => void send({ shadow: !v().shadow })}
                                >
                                    <PageBordersIcon sides={BOX} shadow />
                                </button>
                                <For each={PAGE_SIDES}>
                                    {(side) => (
                                        <button
                                            role="menuitemcheckbox"
                                            aria-checked={v().sides[side.id]}
                                            class="nge-layout-menu__tile"
                                            type="button"
                                            aria-label={t(side.label)}
                                            title={t(side.label)}
                                            onClick={() =>
                                                void send({
                                                    sides: {
                                                        ...v().sides,
                                                        [side.id]: !v().sides[side.id],
                                                    },
                                                })
                                            }
                                        >
                                            <PageBordersIcon
                                                sides={{ ...NO_SIDES, [side.id]: true }}
                                            />
                                        </button>
                                    )}
                                </For>
                            </div>
                        </li>
                        <Submenu label={t('Weight')} menu={weights}>
                            <For each={BORDER_WEIGHTS}>
                                {(w) => (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={v().weight === w.id}
                                            class="nge-menu__item"
                                            type="button"
                                            onClick={() => void send({ size_eighth_pt: w.id })}
                                        >
                                            <bdi>{measureLabel(w.id / 8, 'pt')}</bdi>
                                            <LineSample style="solid" pt={w.id / 8} />
                                        </button>
                                    </li>
                                )}
                            </For>
                        </Submenu>
                        <Submenu label={t('Style')} menu={styles}>
                            <For each={BORDER_STYLES}>
                                {(s) => (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={v().style === s.id}
                                            class="nge-menu__item"
                                            type="button"
                                            onClick={() => void send({ style: s.id })}
                                        >
                                            <span>{t(s.label)}</span>
                                            <LineSample style={s.label} pt={2.25} />
                                        </button>
                                    </li>
                                )}
                            </For>
                        </Submenu>
                        <Submenu label={t('Color')} menu={colors}>
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={v().color === AUTOMATIC}
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => void send({ color: borderColor(AUTOMATIC) })}
                                >
                                    <span>{t('Automatic')}</span>
                                </button>
                            </li>
                            <li role="none">
                                <div class="nge-layout-menu__swatches" role="group" aria-label={t('Colors')}>
                                    <For each={BORDER_COLORS}>
                                        {(c) => (
                                            <button
                                                role="menuitemradio"
                                                aria-checked={v().color === c.id}
                                                class="nge-layout-menu__swatch"
                                                type="button"
                                                aria-label={t(c.label)}
                                                title={t(c.label)}
                                                style={{ '--nge-swatch': c.id }}
                                                onClick={() =>
                                                    void send({ color: borderColor(c.id) })
                                                }
                                            />
                                        )}
                                    </For>
                                </div>
                            </li>
                        </Submenu>
                        <li role="separator" class="nge-menu__separator" />
                        <li role="none">
                            <div class="nge-menu__heading" aria-hidden="true">
                                {t('Apply to')}
                            </div>
                            <div role="group" aria-label={t('Apply to')}>
                                <For each={pageChoices(section()?.section_count ?? 1)}>
                                    {(p) => (
                                        <button
                                            role="menuitemradio"
                                            aria-checked={v().pages === p.id}
                                            class="nge-menu__item"
                                            type="button"
                                            onClick={() => void send({}, p.id)}
                                        >
                                            <span>{t(p.label)}</span>
                                        </button>
                                    )}
                                </For>
                            </div>
                        </li>
                        <li role="separator" class="nge-menu__separator" />
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-menu__item"
                                type="button"
                                disabled={!v().any}
                                title={v().any ? undefined : t('There is no page border here')}
                                onClick={() =>
                                    void send(
                                        { sides: NO_SIDES },
                                        v().pages === 'ThisSection'
                                            ? 'ThisSection'
                                            : 'WholeDocument',
                                    )
                                }
                            >
                                <span>{t('Remove Page Border')}</span>
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
        </div>
    );
};
