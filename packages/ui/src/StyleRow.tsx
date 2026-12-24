/**
 * StyleRow — a row of the style menu (`StylesDropdown`): the button that
 * applies the style (`children`) and, behind "…", a right click or the forward
 * arrow key, what else there is to do with it:
 *
 *   - "Update <style> to match selection" (issue #1299): the style takes the
 *     look of the selected text, and all text in it follows;
 *   - "Edit style…" (issue #21): `StyleEditDialog`. A latent built-in has no
 *     definition to edit until it is used (#785);
 *   - "Delete <style>" (issue #1300), for a style of the user's own: its text
 *     goes to the style it is based on, and Undo brings all of it back.
 *
 * The list opens under its row: beside it the scrolling menu would cut it off.
 */
import { createEffect, Show, type ParentComponent } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    tEngine,
    type StyleGalleryEntry,
} from '@nge/core';
import { createMenu, type MenuController } from './createMenu';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './StyleRow.css';

export interface StyleRowProps {
    /** The menu the row stands in. */
    menu: MenuController;
    entry: StyleGalleryEntry;
    /** A character style; the default one gives text no look of its own, so
     *  there is nothing to change about it. */
    character?: boolean;
    onEdit: () => void;
}

export const StyleRow: ParentComponent<StyleRowProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const more = createMenu({ parent: props.menu });
    const updateGate = protectionGate(state, 'updateStyle');
    const editGate = protectionGate(state, 'modifyStyle');
    const deleteGate = protectionGate(state, 'deleteStyle');
    const name = () => tEngine(props.entry.name);
    const label = () => t('More for {name}', { name: name() });
    const changeable = () => props.character !== true || !props.entry.is_default;

    /* The whole list, where only its first item was scrolled to. */
    createEffect(() => {
        if (more.open()) {
            document.getElementById(more.list.id)?.scrollIntoView({ block: 'nearest' });
        }
    });
    const update = () => {
        props.menu.close();
        void cmd.updateStyle(props.entry.id);
    };
    const edit = () => {
        props.menu.close();
        props.onEdit();
    };
    const remove = () => {
        props.menu.close();
        void cmd.deleteStyle(props.entry.id);
    };

    return (
        <li
            role="none"
            class="nge-styles__row"
            onKeyDown={(e) => {
                if (changeable() && !more.open()) more.trigger.onKeyDown(e);
            }}
            onContextMenu={(e) => {
                e.preventDefault();
                if (changeable()) more.openMenu();
            }}
        >
            {props.children}
            <Show when={changeable()}>
                <button
                    class="nge-styles__more"
                    type="button"
                    role="menuitem"
                    data-nge-beside
                    aria-label={label()}
                    title={label()}
                    {...more.trigger}
                >
                    <Icon name="more" size={16} />
                </button>
            </Show>
            <Show when={more.open()}>
                <ul class="nge-styles__actions" {...more.list}>
                    <li role="none">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitem"
                            data-nge-command="UPDATE_STYLE"
                            disabled={updateGate.locked()}
                            title={updateGate.title(
                                t(
                                    'The style takes the look of the selected text, and all text in it follows',
                                ),
                            )}
                            onClick={update}
                        >
                            {t('Update {name} to match selection', { name: name() })}
                        </button>
                    </li>
                    <Show when={!props.entry.latent}>
                        <li role="none">
                            <button
                                class="nge-menu__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="MODIFY_STYLE"
                                disabled={editGate.locked()}
                                title={editGate.title(
                                    t('Edit the "{name}" style definition', { name: name() }),
                                )}
                                onClick={edit}
                            >
                                {t('Edit style…')}
                            </button>
                        </li>
                    </Show>
                    <Show when={props.entry.own}>
                        <li role="none">
                            <button
                                class="nge-menu__item"
                                type="button"
                                role="menuitem"
                                data-nge-command="DELETE_STYLE"
                                disabled={deleteGate.locked()}
                                title={deleteGate.title(
                                    t('Its text goes to the style it is based on'),
                                )}
                                onClick={remove}
                            >
                                {t('Delete {name}', { name: name() })}
                            </button>
                        </li>
                    </Show>
                </ul>
            </Show>
        </li>
    );
};
