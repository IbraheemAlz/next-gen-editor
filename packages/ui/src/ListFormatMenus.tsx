/**
 * ListFormatMenus — the arrows beside the two list buttons (issues #1221 /
 * #1223), Word for the web's menus: the bullets or the number formats, the ones
 * this document uses, the lists with several levels, "None". One
 * `SetListFormat` each; which paragraphs it reaches is the engine's rule
 * (`engine/src/list_format.rs`: a bare caret changes the whole list, a
 * selection its items alone).
 *
 * The arrow beside the numbers also has Word's "Numbering options" for the
 * caret's item (issue #744), and "Start at…" (`ListStartBox`, issue #1222).
 */
import { createEffect, createSignal, For, Show, type Component, type JSX } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type ListFormat,
    type ListNumbering,
} from '@nge/core';
import { createMenu, type MenuController } from './createMenu';
import { createPopover } from './createPopover';
import { gridKeys } from './gridKeys';
import { Chevron } from './icons';
import { t } from './language';
import { ListStartBox } from './ListStartBox';
import {
    BULLET_COLUMNS,
    BULLETS,
    documentCells,
    languageOf,
    levelCells,
    NUMBER_COLUMNS,
    numberCells,
    sameFormat,
    type FormatCell,
} from './listFormats';
import { protectionGate } from './protectionGate';
import { shownNumbering, type Numbering } from './shownNumbering';
import { SymbolBox } from './SymbolPicker';
import { SIGNS } from './symbolTable';
import './ListFormatMenus.css';

const Arrow: Component<{ name: string; menu: MenuController }> = (props) => {
    const state = createEditorState();
    const gate = protectionGate(state, 'setListFormat', 'setListNumbering', 'toggleList');
    return (
        <button
            class="nge-btn nge-split__arrow"
            type="button"
            aria-label={props.name}
            title={gate.title(props.name)}
            disabled={state.selection() === undefined || gate.locked()}
            {...props.menu.trigger}
        >
            <Chevron />
        </button>
    );
};

/** A sign as large as its cell, or three lines of a list. */
const Sample: Component<{ cell: FormatCell }> = (props) => (
    <Show
        when={props.cell.markers.length > 1}
        fallback={<span class="nge-list-format__sign">{props.cell.markers[0]}</span>}
    >
        <span
            class="nge-list-format__lines"
            data-nested={props.cell.format.type === 'LEVELS' ? '' : undefined}
            data-long={props.cell.markers.some((marker) => marker.length > 7) ? '' : undefined}
        >
            <For each={props.cell.markers}>
                {(marker) => <span class="nge-list-format__line">{marker}</span>}
            </For>
        </span>
    </Show>
);

interface PartsProps {
    kind: 'BULLET' | 'NUMBER';
    shown: Numbering | undefined;
    onPick: (format: ListFormat) => void;
}

/** The three parts of a menu that are made of cells. */
const FormatParts: Component<PartsProps> = (props) => {
    const state = createEditorState();
    const rtl = () => state.paragraphDirection() === 'Rtl';
    const bullets = () => props.kind === 'BULLET';
    const isOn = (format: ListFormat) =>
        format.type === 'LEVELS'
            ? props.shown?.scheme === format.scheme
            : sameFormat(props.shown?.marker, format);

    const Part: Component<{ label: string; cells: readonly FormatCell[]; columns: number }> = (
        part,
    ) => (
        <Show when={part.cells.length > 0}>
            <div class="nge-menu__heading" aria-hidden="true">
                {part.label}
            </div>
            <div
                class="nge-list-format__grid"
                role="group"
                aria-label={part.label}
                style={{ '--nge-list-format-columns': part.columns }}
                onKeyDown={gridKeys(() => part.columns)}
            >
                <For each={part.cells}>
                    {(cell) => {
                        const name = () =>
                            cell.name === undefined ? cell.markers.join(' ') : t(cell.name);
                        return (
                            <button
                                class="nge-list-format__cell"
                                type="button"
                                role="menuitemradio"
                                aria-checked={isOn(cell.format)}
                                aria-label={name()}
                                title={cell.name === undefined ? undefined : name()}
                                lang={cell.name === undefined ? languageOf(cell.markers) : undefined}
                                dir={rtl() ? 'rtl' : 'ltr'}
                                data-nge-command="SET_LIST_FORMAT"
                                onClick={() => props.onPick(cell.format)}
                            >
                                <Sample cell={cell} />
                            </button>
                        );
                    }}
                </For>
            </div>
        </Show>
    );

    return (
        <>
            <Part
                label={bullets() ? t('Bullet Library') : t('Numbering Library')}
                cells={bullets() ? BULLETS : numberCells(rtl())}
                columns={bullets() ? BULLET_COLUMNS : NUMBER_COLUMNS}
            />
            <Part
                label={bullets() ? t('Document Bullets') : t('Document Number Formats')}
                cells={documentCells(props.shown?.used ?? [], props.kind)}
                columns={bullets() ? BULLET_COLUMNS : NUMBER_COLUMNS}
            />
            <Part
                label={t('Lists with several levels')}
                cells={levelCells(rtl())}
                columns={bullets() ? 3 : NUMBER_COLUMNS}
            />
        </>
    );
};

const Item: Component<{ menu: MenuController; onPick: () => void; children: JSX.Element }> = (
    props,
) => (
    <button
        class="nge-menu__item"
        type="button"
        role="menuitem"
        onClick={() => {
            props.menu.close();
            props.onPick();
        }}
    >
        {props.children}
    </button>
);

/** The arrow beside the bullets. */
export const BulletOptions: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const shown = shownNumbering(menu);
    const symbols = createPopover();

    /* The document was closed, or became protected, under the open box. */
    const gate = protectionGate(state, 'setListFormat', 'toggleList');
    createEffect(() => {
        if (state.selection() === undefined || gate.locked()) symbols.close('leave');
    });

    return (
        <>
            <Arrow name={t('Bullet options')} menu={menu} />
            <Show when={menu.open()}>
                <div class="nge-menu nge-list-format" {...menu.list}>
                    <FormatParts
                        kind="BULLET"
                        shown={shown()}
                        onPick={(format) => {
                            menu.close();
                            void cmd.setListFormat(format);
                        }}
                    />
                    <div role="separator" class="nge-menu__separator" />
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitem"
                        aria-haspopup="dialog"
                        onClick={() => {
                            menu.close({ restoreFocus: false });
                            symbols.show();
                        }}
                    >
                        {t('Define New Bullet…')}
                    </button>
                    <Item menu={menu} onPick={() => void cmd.toggleList('Off')}>
                        {t('None')}
                    </Item>
                </div>
            </Show>
            <Show when={symbols.open()}>
                <SymbolBox
                    popover={symbols}
                    table={SIGNS}
                    label={t('Bullet symbol')}
                    example={t('arrow')}
                    onPick={async (entry) => {
                        const evt = await cmd.setListFormat({ type: 'BULLET', text: entry.char });
                        if (evt.type === 'ERROR') return undefined;
                        symbols.close();
                        return '';
                    }}
                />
            </Show>
        </>
    );
};

const NUMBERING: readonly { mode: ListNumbering; label: string; title: string }[] = [
    { mode: 'Restart', label: 'Restart at 1', title: 'Start this list again at 1' },
    {
        mode: 'Continue',
        label: 'Continue numbering',
        title: 'Continue the numbering of the previous list',
    },
];

/** The arrow beside the numbers. */
export const NumberingOptions: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const shown = shownNumbering(menu);
    const inList = () => state.listIlvl() !== undefined;
    const start = createPopover({
        onOpen: (box) => box.querySelector('input')?.select(),
    });
    const [first, setFirst] = createSignal<number>();

    const gate = protectionGate(state, 'setListNumbering');
    createEffect(() => {
        if (state.selection() === undefined || gate.locked()) start.close('leave');
    });

    return (
        <>
            <Arrow name={t('Numbering options')} menu={menu} />
            <Show when={menu.open()}>
                <div class="nge-menu nge-list-format" {...menu.list}>
                    <FormatParts
                        kind="NUMBER"
                        shown={shown()}
                        onPick={(format) => {
                            menu.close();
                            void cmd.setListFormat(format);
                        }}
                    />
                    <div role="separator" class="nge-menu__separator" />
                    <For each={NUMBERING}>
                        {(choice) => (
                            <button
                                class="nge-menu__item"
                                type="button"
                                role="menuitem"
                                disabled={!inList()}
                                title={t(inList() ? choice.title : 'Place the caret in a list item')}
                                onClick={() => {
                                    menu.close();
                                    void cmd.setListNumbering(choice.mode);
                                }}
                            >
                                {t(choice.label)}
                            </button>
                        )}
                    </For>
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitem"
                        aria-haspopup="dialog"
                        disabled={shown()?.number === undefined}
                        title={
                            shown()?.number === undefined
                                ? t('Place the caret in a numbered item')
                                : t('Give this item a number, the ones behind it count on')
                        }
                        onClick={() => {
                            setFirst(shown()?.number);
                            menu.close({ restoreFocus: false });
                            start.show();
                        }}
                    >
                        {t('Start at…')}
                    </button>
                    <Item menu={menu} onPick={() => void cmd.toggleList('Off')}>
                        {t('None')}
                    </Item>
                </div>
            </Show>
            <Show when={start.open()}>
                <ListStartBox popover={start} number={first() ?? 1} />
            </Show>
        </>
    );
};
