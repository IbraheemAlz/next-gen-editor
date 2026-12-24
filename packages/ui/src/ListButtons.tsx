/**
 * ListButtons — bullets, numbering and its options, and leaving the list.
 *
 * A list button is a switch, as in Word: it posts what its key posts
 * (`FormatSelection`, issue #848), so the engine starts or joins a list by its
 * one rule (#689) and takes the list away where every paragraph of its live
 * selection is in one of that kind already.
 *
 * The arrow beside each is `ListFormatMenus.tsx`.
 */
import type { Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withShortcut,
    type FormatShortcutId,
    type ListKind,
    type SelectionFormat,
} from '@nge/core';
import { Icon, type IconName } from './icons';
import { t } from './language';
import { BulletOptions, NumberingOptions } from './ListFormatMenus';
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

export const ListButtons: Component = () => (
    <>
        <div class="nge-split">
            <ListButton
                label={t('Bulleted list')}
                icon="bullets"
                kind="Bullet"
                op="BulletList"
                shortcut="bullet-list"
            />
            <BulletOptions />
        </div>
        <div class="nge-split">
            <ListButton
                label={t('Numbered list')}
                icon="numbering"
                kind="Number"
                op="NumberedList"
                shortcut="numbered-list"
            />
            <NumberingOptions />
        </div>
    </>
);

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
