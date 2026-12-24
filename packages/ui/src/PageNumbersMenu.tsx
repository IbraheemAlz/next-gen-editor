/**
 * PageNumbersMenu — Insert > Page Numbers (issue #863): the number of each page
 * at its top or bottom, left, centred or right, alone or as "Page 1 of 5"
 * (`Command::SetPageNumbers`, one undo step). It is a field, so it counts by
 * itself; a choice replaces the number that is there.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BridgePageNumbers,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon, Tick } from './icons';
import { PageNumberIcon } from './layoutIcons';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';

const EDGES = [
    { edge: 'Top', label: 'Top of page' },
    { edge: 'Bottom', label: 'Bottom of page' },
] as const;
const SIDES = [
    { side: 'Left', label: 'Left' },
    { side: 'Center', label: 'Center' },
    { side: 'Right', label: 'Right' },
] as const;

export const PageNumbersMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const [total, setTotal] = createSignal(false);
    const gate = protectionGate(state, 'setPageNumbers');
    const blocked = () => gate.refusal()?.title ?? untrackedReason(state);

    const choose = async (numbers: BridgePageNumbers | undefined) => {
        menu.close();
        await cmd.setPageNumbers(numbers);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={blocked() ?? 'Number the pages in their header or footer'}
                disabled={state.selection() === undefined || blocked() !== undefined}
                {...menu.trigger}
            >
                <Icon name="page-number" />
                <span class="nge-btn__word">Page Numbers</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={EDGES}>
                        {({ edge, label }) => (
                            <li role="none">
                                <div class="nge-menu__heading" id={`${menu.list.id}-${edge}`}>
                                    {label}
                                </div>
                                <ul
                                    class="nge-menu__group"
                                    role="group"
                                    aria-labelledby={`${menu.list.id}-${edge}`}
                                >
                                    <For each={SIDES}>
                                        {(at) => (
                                            <li role="none">
                                                <button
                                                    class="nge-menu__item"
                                                    type="button"
                                                    role="menuitem"
                                                    aria-label={`${label}, ${at.label.toLowerCase()}`}
                                                    onClick={() =>
                                                        void choose({
                                                            edge,
                                                            side: at.side,
                                                            total: total(),
                                                        })
                                                    }
                                                >
                                                    <PageNumberIcon edge={edge} side={at.side} />
                                                    {at.label}
                                                </button>
                                            </li>
                                        )}
                                    </For>
                                </ul>
                            </li>
                        )}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitemcheckbox"
                            aria-checked={total()}
                            onClick={() => setTotal(!total())}
                        >
                            <Tick on={total()} />
                            <span>
                                With the page count
                                <span class="nge-menu__hint">Page 1 of 5</span>
                            </span>
                        </button>
                    </li>
                    <li role="none">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitem"
                            onClick={() => void choose(undefined)}
                        >
                            <Tick on={false} />
                            Remove page numbers
                        </button>
                    </li>
                </ul>
            </Show>
        </div>
    );
};
