/**
 * ListButtons — bullets, numbering and its options, and leaving the list.
 *
 * A list button is a switch, as in Word: it posts what its key posts
 * (`FormatSelection`, issue #848), so the engine starts or joins a list by its
 * one rule (#689) and takes the list away where every paragraph of its live
 * selection is in one of that kind already.
 *
 * Issue #744 — the arrow beside the numbers opens "Numbering options": Word's
 * "Restart at 1" and "Continue numbering" on the caret's item.
 */
import { For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withShortcut,
    type FormatShortcutId,
    type ListKind,
    type ListNumbering,
    type SelectionFormat,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon, type IconName } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

const ListButton: Component<{
    label: string;
    icon: IconName;
    kind: ListKind;
    op: SelectionFormat;
    shortcut: FormatShortcutId;
}> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - lists are refused by every protection mode. */
    const gate = protectionGate(state, 'formatSelection');
    const on = () => state.listKind() === props.kind;
    return (
        <button
            class="nge-btn nge-btn--icon"
            type="button"
            aria-label={props.label}
            aria-pressed={on()}
            data-active={on()}
            title={gate.title(withShortcut(props.label, props.shortcut))}
            disabled={state.selection() === undefined || gate.locked()}
            onClick={() => void cmd.formatSelection(props.op)}
        >
            <Icon name={props.icon} />
        </button>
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

export const ListButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setListNumbering');
    const inList = () => state.listIlvl() !== undefined;

    return (
        <>
            <ListButton
                label={t('Bulleted list')}
                icon="bullets"
                kind="Bullet"
                op="BulletList"
                shortcut="bullet-list"
            />
            <div class="nge-split">
                <ListButton
                    label={t('Numbered list')}
                    icon="numbering"
                    kind="Number"
                    op="NumberedList"
                    shortcut="numbered-list"
                />
                <button
                    class="nge-btn nge-split__arrow"
                    type="button"
                    aria-label={t('Numbering options')}
                    title={gate.title(t('Numbering options'))}
                    disabled={state.selection() === undefined || gate.locked()}
                    {...menu.trigger}
                >
                    <Chevron />
                </button>
                <Show when={menu.open()}>
                    <ul class="nge-menu" {...menu.list}>
                        <For each={NUMBERING}>
                            {(choice) => (
                                <li role="none">
                                    <button
                                        class="nge-menu__item"
                                        type="button"
                                        role="menuitem"
                                        disabled={!inList()}
                                        title={
                                            t(
                                                inList()
                                                    ? choice.title
                                                    : 'Place the caret in a list item',
                                            )
                                        }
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
            </div>
        </>
    );
};

/** Leave the list, whatever kind it is. */
export const RemoveListButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'toggleList');
    return (
        <button
            class="nge-btn"
            type="button"
            aria-label={t('Remove list')}
            title={gate.title(t('Remove the bullet or number from the selected paragraphs'))}
            disabled={state.selection() === undefined || gate.locked()}
            onClick={() => void cmd.toggleList('Off')}
        >
            <Icon name="list-remove" />
            <span class="nge-btn__word">{t('Remove list')}</span>
        </button>
    );
};
