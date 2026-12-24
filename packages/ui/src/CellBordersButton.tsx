/**
 * CellBordersButton — issue #1067: "Borders" of the Table tab. Each line of
 * the selected cells goes on or off with one click and one undo step, the two
 * across a cell too; "Borders and Shading…" has styles, widths and fills.
 */
import { createEffect, createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type TablePropertiesReport,
} from '@nge/core';
import {
    choicePatch,
    DIAGONALS,
    isChosen,
    BORDER_NAMES,
    SIDES,
    type CellLine,
    type LineChoice,
} from './cellPropertiesForm';
import { CellPropertiesDialog } from './CellPropertiesDialog';
import { createMenu } from './createMenu';
import { createTableTools } from './createTableTools';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { LineSketch } from './LineSketch';
import { protectionGate } from './protectionGate';
import './CellBordersButton.css';

const line = (choice: CellLine) => ({ choice, label: BORDER_NAMES[choice], lines: [choice] });
const GROUPS: { choice: LineChoice; label: string; lines: readonly CellLine[] }[][] = [
    [line('bottom'), line('top'), line('left'), line('right')],
    [
        { choice: 'none', label: 'No border', lines: [] },
        { choice: 'all', label: 'All borders', lines: SIDES },
    ],
    DIAGONALS.map(line),
];
const DRAWN = { style: 'Single', size_eighth_pt: 6, color: undefined } as const;

export const CellBordersButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const menu = createMenu();
    const [dialog, setDialog] = createSignal<TablePropertiesReport>();
    /* Issue #449 — the protection modes refuse every table edit. */
    const gate = protectionGate(state, 'setTableProperties');

    /* The menu shows which lines are on: ask when it opens. */
    createEffect(() => {
        if (menu.open()) void tools.read();
    });
    const pick = async (choice: LineChoice) => {
        menu.close();
        const table = await tools.read();
        if (table) await cmd.setTableProperties(table.table_path, choicePatch(choice, table));
    };
    const openDialog = async () => {
        menu.close();
        setDialog(await tools.read());
    };
    const isOn = (choice: LineChoice) => {
        const table = state.tableProperties();
        return table !== undefined && isChosen(choice, table);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Cell borders')}
                disabled={!tools.inTable() || gate.locked()}
                title={gate.title(
                    t(
                        tools.inTable()
                            ? 'Lines and fill of the selected cells'
                            : 'Cell borders: place the cursor in a table first',
                    ),
                )}
                {...menu.trigger}
            >
                <Icon name="borders" />
                <span class="nge-btn__word">{t('Borders')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={GROUPS}>
                        {(group) => (
                            <>
                                <For each={group}>
                                    {(entry) => (
                                        <li role="none">
                                            <button
                                                class="nge-menu__item nge-cellborders__item"
                                                type="button"
                                                role="menuitemcheckbox"
                                                aria-checked={isOn(entry.choice)}
                                                onClick={() => void pick(entry.choice)}
                                            >
                                                <LineSketch
                                                    size={16}
                                                    lines={Object.fromEntries(
                                                        entry.lines.map((l) => [l, DRAWN]),
                                                    )}
                                                />
                                                {t(entry.label)}
                                            </button>
                                        </li>
                                    )}
                                </For>
                                <li role="separator" class="nge-menu__separator" />
                            </>
                        )}
                    </For>
                    <li role="none">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitem"
                            onClick={() => void openDialog()}
                        >
                            {t('Borders and Shading…')}
                        </button>
                    </li>
                </ul>
            </Show>
            <CellPropertiesDialog table={dialog()} onClose={() => setDialog(undefined)} />
        </div>
    );
};
