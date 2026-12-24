/**
 * InsertTableButton — Insert > Table (issue #1049): Word's grid of squares, as
 * many columns and rows as the pointer (or the arrow keys) covers, put in at
 * the engine's caret (`Command::InsertTableAtCaret`); a dialog for more.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createPopover } from './createPopover';
import { Chevron, Icon } from './icons';
import { InsertTableDialog } from './InsertTableDialog';
import { protectionGate } from './protectionGate';
import './InsertTableButton.css';

/** Word's grid. */
const ROWS = 8;
const COLUMNS = 10;
const CELLS = Array.from({ length: ROWS * COLUMNS }, (_, at) => ({
    at,
    row: Math.floor(at / COLUMNS) + 1,
    column: (at % COLUMNS) + 1,
}));

export const InsertTableButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /** The square the pointer or the keyboard is on. */
    const [at, setAt] = createSignal(0);
    const [choosing, setChoosing] = createSignal(false);
    let grid: HTMLDivElement | undefined;

    const ready = createMemo(() => state.selection() !== undefined);
    /* Issue #449 - INSERT_TABLE is refused by every protection mode. */
    const gate = protectionGate(state, 'insertTableAtCaret');
    const covered = () => CELLS[at()] ?? { row: 1, column: 1 };

    const goTo = (to: number) => {
        setAt(to);
        grid?.querySelector<HTMLElement>(`[data-at="${to}"]`)?.focus();
    };
    const popover = createPopover({ onOpen: () => goTo(0) });

    const insert = async (rows: number, columns: number) => {
        popover.close();
        await cmd.insertTableAtCaret(rows, columns);
    };

    const onKeyDown = (e: KeyboardEvent) => {
        if (e.ctrlKey || e.metaKey || e.altKey) return;
        const forward =
            grid && getComputedStyle(grid).direction === 'rtl' ? 'ArrowLeft' : 'ArrowRight';
        const { row, column } = covered();
        const to =
            e.key === 'ArrowUp'
                ? [row - 1, column]
                : e.key === 'ArrowDown'
                  ? [row + 1, column]
                  : e.key === 'ArrowLeft' || e.key === 'ArrowRight'
                    ? [row, column + (e.key === forward ? 1 : -1)]
                    : e.key === 'Home'
                      ? [row, 1]
                      : e.key === 'End'
                        ? [row, COLUMNS]
                        : undefined;
        if (!to) return;
        e.preventDefault();
        const [r = 1, c = 1] = to;
        if (r >= 1 && r <= ROWS && c >= 1 && c <= COLUMNS) goTo((r - 1) * COLUMNS + c - 1);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn nge-itable"
                type="button"
                aria-label="Insert table"
                title={gate.title('Insert a table')}
                disabled={!ready() || gate.locked()}
                {...popover.trigger}
            >
                <Icon name="table" />
                <span class="nge-btn__word">Table</span>
                <Chevron />
            </button>
            <Show when={popover.open()}>
                <div class="nge-popover" aria-label="Insert table" {...popover.box}>
                    <div class="nge-itable__size" aria-hidden="true">
                        {covered().column} × {covered().row} table
                    </div>
                    <div
                        ref={grid}
                        class="nge-itable__grid"
                        role="group"
                        aria-label="Columns and rows"
                        onKeyDown={onKeyDown}
                    >
                        <For each={CELLS}>
                            {(cell) => (
                                <button
                                    class="nge-itable__cell"
                                    type="button"
                                    data-at={cell.at}
                                    data-covered={
                                        cell.row <= covered().row &&
                                        cell.column <= covered().column
                                    }
                                    tabIndex={at() === cell.at ? 0 : -1}
                                    aria-label={`Insert ${cell.column}×${cell.row} table`}
                                    onPointerEnter={() => setAt(cell.at)}
                                    onClick={() => void insert(cell.row, cell.column)}
                                />
                            )}
                        </For>
                    </div>
                    <button
                        class="nge-menu__item nge-itable__more"
                        type="button"
                        onClick={() => {
                            popover.close();
                            setChoosing(true);
                        }}
                    >
                        Choose columns and rows…
                    </button>
                </div>
            </Show>
            <InsertTableDialog open={choosing()} onClose={() => setChoosing(false)} />
        </div>
    );
};
