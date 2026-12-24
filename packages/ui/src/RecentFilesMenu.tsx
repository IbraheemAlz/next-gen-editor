/**
 * RecentFilesMenu — File > Recent files (issue #1188): the list of
 * `recentFiles.ts`, newest first. A row opens its file; the cross behind it, or
 * the Delete key on the row, takes it off the list, and the list stays open.
 */
import { For, Show, createUniqueId, type Component } from 'solid-js';
import { interfaceLocale } from '@nge/core';
import { createMenu, type MenuController } from './createMenu';
import { Icon } from './icons';
import { t } from './language';
import { middleCut } from './middleCut';
import { shortWhen, type RecentFile, type RecentFiles } from './recentFiles';
import './RecentFilesMenu.css';

/** So many letters of a name are shown. */
const LETTERS = 42;

export interface RecentFilesMenuProps {
    /** The File menu. */
    parent: MenuController;
    recent: RecentFiles;
    onOpen: (file: RecentFile) => void;
}

export const RecentFilesMenu: Component<RecentFilesMenuProps> = (props) => {
    const menu = createMenu({ parent: props.parent });
    const hint = createUniqueId();
    const files = () => props.recent.files();

    /** The row behind it has the keys then, else the one before. */
    const takeOff = (file: RecentFile, row: HTMLElement): void => {
        const isFile = (el: Element | null) => el?.classList.contains('nge-recent__row') === true;
        const { nextElementSibling: next, previousElementSibling: before } = row;
        const other = isFile(next) ? next : before;
        if (other === null) props.parent.close();
        else other.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
        void props.recent.remove(file);
    };

    return (
        <li role="none" class="nge-menu__anchor">
            <button
                class="nge-menu__item nge-fm__item"
                type="button"
                role="menuitem"
                disabled={files().length === 0}
                title={files().length === 0 ? t('Files you open or save appear here') : undefined}
                {...menu.trigger}
            >
                <span>{t('Recent files')}</span>
                <span class="nge-menu__more" aria-hidden="true" />
            </button>
            <Show when={menu.open()}>
                <ul
                    class="nge-menu nge-menu--sub nge-fm__menu nge-fm__submenu nge-recent"
                    {...menu.list}
                >
                    <For each={files()}>
                        {(file) => {
                            let row!: HTMLLIElement;
                            return (
                                <li role="none" class="nge-recent__row" ref={row}>
                                    <button
                                        class="nge-menu__item nge-fm__item"
                                        type="button"
                                        role="menuitem"
                                        title={file.name}
                                        aria-describedby={hint}
                                        aria-keyshortcuts="Delete"
                                        data-nge-command="OPEN_DOCUMENT"
                                        onClick={() => props.onOpen(file)}
                                        onKeyDown={(e) => {
                                            if (e.key !== 'Delete') return;
                                            e.preventDefault();
                                            takeOff(file, row);
                                        }}
                                    >
                                        <bdi>
                                            {middleCut(file.name, (part) => part.length <= LETTERS)}
                                        </bdi>
                                        <span class="nge-menu__aside">
                                            {shortWhen(file.at, Date.now(), interfaceLocale())}
                                        </span>
                                    </button>
                                    {/* For the pointer: the keys have Delete. */}
                                    <button
                                        class="nge-recent__off"
                                        type="button"
                                        tabindex="-1"
                                        aria-hidden="true"
                                        title={t('Remove from the list')}
                                        onClick={() => takeOff(file, row)}
                                    >
                                        <Icon name="close" size={14} />
                                    </button>
                                </li>
                            );
                        }}
                    </For>
                    <li class="nge-menu__separator" role="separator" />
                    <li role="none">
                        <button
                            class="nge-menu__item nge-fm__item"
                            type="button"
                            role="menuitem"
                            onClick={() => {
                                props.parent.close();
                                void props.recent.clear();
                            }}
                        >
                            {t('Clear the list')}
                        </button>
                    </li>
                    <li role="none" class="nge-menu__hint nge-recent__hint" id={hint}>
                        {t('Delete takes a file off this list. The file itself stays.')}
                    </li>
                </ul>
            </Show>
        </li>
    );
};
