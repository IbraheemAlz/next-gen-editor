/**
 * ListFormatMenus — the arrows beside the two list buttons (issue #1221): the
 * bullet or the number format of the list the caret is in, or of the one that
 * begins with the choice. One `SetListFormat` each; which paragraphs it reaches
 * is the engine's rule (`engine/src/list_format.rs`).
 *
 * The arrow beside the numbers also has Word's "Numbering options" for the
 * caret's item (issue #744).
 */
import { createEffect, createSignal, For, on, Show, type Accessor, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type Event as EngineEvent,
    type ListFormat,
    type ListNumbering,
} from '@nge/core';
import { createMenu, type MenuController } from './createMenu';
import { createPopover } from './createPopover';
import { Chevron } from './icons';
import { t } from './language';
import { BULLETS, isShown, numberRows } from './listFormats';
import { protectionGate } from './protectionGate';
import { SymbolBox } from './SymbolPicker';
import { SIGNS } from './symbolTable';
import './ListFormatMenus.css';

type Numbering = Extract<EngineEvent, { type: 'NUMBERING' }>;

/** What the caret's list shows, asked when `menu` opens. The answer comes
 *  behind the rows: the one that is on then takes the focus from the first,
 *  unless the keyboard is on its way already. */
function shownNumbering(menu: MenuController): Accessor<Numbering | undefined> {
    const cmd = createEditorCommands();
    const [shown, setShown] = createSignal<Numbering>();
    createEffect(
        on(menu.open, (open) => {
            setShown(undefined);
            if (!open) return;
            void cmd.getNumbering().then((evt) => {
                if (evt.type !== 'NUMBERING' || !menu.open()) return;
                setShown(evt);
                const at = document.activeElement;
                const rows = at?.closest('[role="menu"]')?.querySelectorAll('[role^="menuitem"]');
                if (at !== null && at === rows?.[0]) menu.openMenu();
            });
        }),
    );
    return shown;
}

const Arrow: Component<{ name: string; menu: MenuController }> = (props) => {
    const state = createEditorState();
    const gate = protectionGate(state, 'setListFormat', 'setListNumbering');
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

/** The arrow beside the bullets. */
export const BulletOptions: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const shown = shownNumbering(menu);
    const symbols = createPopover();

    /* The document was closed, or became protected, under the open box. */
    const gate = protectionGate(state, 'setListFormat');
    createEffect(() => {
        if (state.selection() === undefined || gate.locked()) symbols.close('leave');
    });

    const choose = (text: string) => cmd.setListFormat({ type: 'BULLET', text });

    return (
        <>
            <Arrow name={t('Bullet options')} menu={menu} />
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={BULLETS}>
                        {(bullet) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={isShown(shown()?.marker, {
                                        type: 'BULLET',
                                        text: bullet.text,
                                    })}
                                    data-nge-command="SET_LIST_FORMAT"
                                    onClick={() => {
                                        menu.close();
                                        void choose(bullet.text);
                                    }}
                                >
                                    <span class="nge-list-format__sign" aria-hidden="true">
                                        {bullet.text}
                                    </span>
                                    {t(bullet.name)}
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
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
                            {t('Other symbol…')}
                        </button>
                    </li>
                </ul>
            </Show>
            <Show when={symbols.open()}>
                <SymbolBox
                    popover={symbols}
                    table={SIGNS}
                    label={t('Bullet symbol')}
                    example="arrow"
                    onPick={async (entry) => {
                        const evt = await choose(entry.char);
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
    const choose = (format: ListFormat) => {
        menu.close();
        void cmd.setListFormat(format);
    };

    return (
        <>
            <Arrow name={t('Numbering options')} menu={menu} />
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={numberRows(state.paragraphDirection() === 'Rtl')}>
                        {(row) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={isShown(shown()?.marker, row.format)}
                                    data-nge-command="SET_LIST_FORMAT"
                                    onClick={() => choose(row.format)}
                                >
                                    <span class="nge-list-format__numbers" dir={row.dir}>
                                        {row.sample}
                                    </span>
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <For each={NUMBERING}>
                        {(choice) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitem"
                                    disabled={!inList()}
                                    title={t(
                                        inList() ? choice.title : 'Place the caret in a list item',
                                    )}
                                    onClick={() => {
                                        menu.close();
                                        void cmd.setListNumbering(choice.mode);
                                    }}
                                >
                                    {t(choice.label)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </>
    );
};
