/**
 * DropCapMenu — Word's Drop Cap (issue #865): the first letter of the
 * caret's paragraph as tall as its first lines, dropped into the text or in
 * the margin (`Command::SetDropCap`), and the options dialog. A choice keeps
 * the lines, the distance and the font of the drop cap that is there.
 *
 * Closed with the reason where there can be none, and while Track Changes is
 * on (`untrackedReason`: the letter's move cannot be recorded yet).
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BridgeDropCap,
    type DropCapKind,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron } from './icons';
import { DropCapDialog } from './DropCapDialog';
import { DROP_CAP_KINDS } from './dropCapModel';
import { t } from './language';
import { DropCapIcon } from './layoutIcons';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import './LayoutMenu.css';

const NO_LETTER =
    'A drop cap needs a paragraph that begins with a letter, outside lists, tables and headers';

export const DropCapMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const gate = protectionGate(state, 'setDropCap');
    const closed = () =>
        untrackedReason(state) ?? (state.dropCap() === undefined ? t(NO_LETTER) : undefined);

    const choose = async (now: BridgeDropCap, kind: DropCapKind) => {
        menu.close();
        await cmd.setDropCap({ ...now, kind });
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(
                    closed() ?? t('Drop Cap: make the first letter of the paragraph a large one'),
                )}
                disabled={closed() !== undefined || gate.locked()}
                {...menu.trigger}
            >
                <DropCapIcon size={20} />
                <span class="nge-btn__word">{t('Drop Cap')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? state.dropCap() : undefined}>
                {(now) => (
                    <ul class="nge-menu" {...menu.list}>
                        <For each={DROP_CAP_KINDS}>
                            {(k) => (
                                <li role="none">
                                    <button
                                        role="menuitemradio"
                                        aria-checked={now().kind === k.id}
                                        class="nge-menu__item"
                                        type="button"
                                        onClick={() => void choose(now(), k.id)}
                                    >
                                        <span>{t(k.label)}</span>
                                    </button>
                                </li>
                            )}
                        </For>
                        <li role="separator" class="nge-menu__separator" />
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-menu__item"
                                type="button"
                                onClick={() => {
                                    menu.close();
                                    setDialogOpen(true);
                                }}
                            >
                                <span>{t('Drop Cap Options...')}</span>
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
            <DropCapDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
        </div>
    );
};
