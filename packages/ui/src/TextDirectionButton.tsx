/**
 * TextDirectionButton — issue #1061: "Text Direction" of the Table tab. The
 * text of the selected cells runs across, down or up; one choice is one undo
 * step, and the menu shows the one the cells have.
 */
import { createEffect, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type CellTextDirection } from '@nge/core';
import { createMenu } from './createMenu';
import { createTableTools } from './createTableTools';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './TextDirectionButton.css';

const DIRECTIONS: { id: CellTextDirection; label: string }[] = [
    { id: 'Horizontal', label: 'Horizontal' },
    { id: 'Down', label: 'Rotate all text 90°' },
    { id: 'Up', label: 'Rotate all text 270°' },
];

const Sketch: Component<{ of: CellTextDirection; size: number }> = (p) => (
    <span class="nge-textdir" data-direction={p.of} aria-hidden="true">
        <Icon name="text-line" size={p.size} />
    </span>
);

export const TextDirectionButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const menu = createMenu();
    /* Issue #449 — the protection modes refuse every table edit. */
    const gate = protectionGate(state, 'setTableProperties');

    /* The menu shows the cells' direction: ask when it opens. */
    createEffect(() => {
        if (menu.open()) void tools.read();
    });
    const choose = (direction: CellTextDirection) => {
        menu.close();
        void tools.turnText(direction);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Text direction')}
                disabled={!tools.inTable() || gate.locked()}
                title={gate.title(
                    t(
                        tools.inTable()
                            ? 'Turn the text of the selected cells'
                            : 'Text direction: place the cursor in a table first',
                    ),
                )}
                {...menu.trigger}
            >
                <Sketch of="Down" size={20} />
                <span class="nge-btn__word">{t('Text Direction')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={DIRECTIONS}>
                        {(d) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={state.tableProperties()?.text_direction === d.id}
                                    onClick={() => choose(d.id)}
                                >
                                    <Sketch of={d.id} size={20} />
                                    {t(d.label)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
