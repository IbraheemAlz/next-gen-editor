/**
 * PageBordersMenu — Word's Layout > Page Borders (issue #865): the sides,
 * the weight, style and colour of the line, the pages that have it, and
 * "Remove Page Border" (`Command::SetPageBorders`).
 *
 * Every choice is one command and shows on the page at once: a weight, a
 * style, a colour or a choice of pages on a page without a border draws the
 * box with it. What is checked is read back from the engine. The sides are
 * the page's own, so the buttons do not mirror in a right-to-left document.
 *
 * The borders belong to the section ("This section": every one the selection
 * touches, issue #998), and a tracked section change is one the engine cannot
 * record yet: with Track Changes on the menu is closed and says so
 * (`untrackedReason`).
 */
import { createMemo, For, Show, type Component, type JSX } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type PageBorderPages,
    type PageBordersPatch,
} from '@nge/core';
import { createMenu, type MenuController } from './createMenu';
import { PageBordersIcon } from './layoutIcons';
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
import { untrackedReason } from './reviewGate';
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
    <li role="none" class="nge-layout-menu__anchor">
        <button
            role="menuitem"
            class="nge-layout-menu__item"
            type="button"
            {...props.menu.trigger}
        >
            <span>{props.label}</span>
            <span class="nge-layout-menu__more" aria-hidden="true" />
        </button>
        <Show when={props.menu.open()}>
            <ul class="nge-layout-menu__list nge-layout-menu__list--sub" {...props.menu.list}>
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
        <div class="nge-layout-menu">
            <button
                class="nge-btn nge-layout__btn"
                type="button"
                title={
                    untrackedReason(state) ??
                    gate.title('Page Borders: draw a border around the page')
                }
                disabled={
                    view() === undefined || gate.locked() || untrackedReason(state) !== undefined
                }
                {...menu.trigger}
            >
                <PageBordersIcon sides={BOX} size={16} />
                <span class="nge-layout__label">Page Borders</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open() ? view() : undefined}>
                {(v) => (
                    <ul class="nge-layout-menu__list" {...menu.list}>
                        <li role="none">
                            <div class="nge-layout-menu__row" role="group" aria-label="Sides">
                                <button
                                    role="menuitemcheckbox"
                                    aria-checked={isBox(v().sides)}
                                    class="nge-layout-menu__tile"
                                    type="button"
                                    aria-label="Box"
                                    title="Box"
                                    onClick={() =>
                                        void send({ sides: isBox(v().sides) ? NO_SIDES : BOX })
                                    }
                                >
                                    <PageBordersIcon sides={BOX} />
                                </button>
                                <For each={PAGE_SIDES}>
                                    {(side) => (
                                        <button
                                            role="menuitemcheckbox"
                                            aria-checked={v().sides[side.id]}
                                            class="nge-layout-menu__tile"
                                            type="button"
                                            aria-label={side.label}
                                            title={side.label}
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
                        <Submenu label="Weight" menu={weights}>
                            <For each={BORDER_WEIGHTS}>
                                {(w) => (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={v().weight === w.id}
                                            class="nge-layout-menu__item"
                                            type="button"
                                            onClick={() => void send({ size_eighth_pt: w.id })}
                                        >
                                            <bdi>{w.label}</bdi>
                                            <LineSample style="solid" pt={w.id / 8} />
                                        </button>
                                    </li>
                                )}
                            </For>
                        </Submenu>
                        <Submenu label="Style" menu={styles}>
                            <For each={BORDER_STYLES}>
                                {(s) => (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={v().style === s.id}
                                            class="nge-layout-menu__item"
                                            type="button"
                                            onClick={() => void send({ style: s.id })}
                                        >
                                            <span>{s.label}</span>
                                            <LineSample style={s.label} pt={2.25} />
                                        </button>
                                    </li>
                                )}
                            </For>
                        </Submenu>
                        <Submenu label="Color" menu={colors}>
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={v().color === AUTOMATIC}
                                    class="nge-layout-menu__item"
                                    type="button"
                                    onClick={() => void send({ color: borderColor(AUTOMATIC) })}
                                >
                                    <span>Automatic</span>
                                </button>
                            </li>
                            <li role="none">
                                <div class="nge-layout-menu__swatches" role="group" aria-label="Colors">
                                    <For each={BORDER_COLORS}>
                                        {(c) => (
                                            <button
                                                role="menuitemradio"
                                                aria-checked={v().color === c.id}
                                                class="nge-layout-menu__swatch"
                                                type="button"
                                                aria-label={c.label}
                                                title={c.label}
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
                        <li role="separator" class="nge-layout-menu__sep" />
                        <li role="none">
                            <div class="nge-layout-menu__heading" aria-hidden="true">
                                Apply to
                            </div>
                            <div role="group" aria-label="Apply to">
                                <For each={pageChoices(section()?.section_count ?? 1)}>
                                    {(p) => (
                                        <button
                                            role="menuitemradio"
                                            aria-checked={v().pages === p.id}
                                            class="nge-layout-menu__item"
                                            type="button"
                                            onClick={() => void send({}, p.id)}
                                        >
                                            <span>{p.label}</span>
                                        </button>
                                    )}
                                </For>
                            </div>
                        </li>
                        <li role="separator" class="nge-layout-menu__sep" />
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-layout-menu__item"
                                type="button"
                                disabled={!v().any}
                                title={v().any ? undefined : 'There is no page border here'}
                                onClick={() =>
                                    void send(
                                        { sides: NO_SIDES },
                                        v().pages === 'ThisSection'
                                            ? 'ThisSection'
                                            : 'WholeDocument',
                                    )
                                }
                            >
                                <span>Remove Page Border</span>
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
        </div>
    );
};
