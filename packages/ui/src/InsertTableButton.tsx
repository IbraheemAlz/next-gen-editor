/**
 * InsertTableButton — Word's Insert > Table (issue #1049): a grid of squares,
 * one table size each, and a dialog for a larger one. The table goes where the
 * ENGINE's caret is (`INSERT_TABLE_AT_CARET`, issue #600).
 *
 * The marked square is the one with the focus: the pointer moves it, the arrow
 * keys move it, and a screen reader says its size.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { InsertTableDialog } from './InsertTableDialog';
import { protectionGate } from './protectionGate';
import { GRID, moveInGrid, sizeName, type TableSize } from './tableSizeModel';
import './InsertTableButton.css';
import './LayoutMenu.css';

const SQUARES: readonly TableSize[] = Array.from({ length: GRID.cols * GRID.rows }, (_, i) => ({
    cols: (i % GRID.cols) + 1,
    rows: Math.floor(i / GRID.cols) + 1,
}));

const squareId = ({ cols, rows }: TableSize) => `${cols}x${rows}`;

export const InsertTableButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - INSERT_TABLE is refused by every protection mode. */
    const gate = protectionGate(state, 'insertTableAtCaret');
    const ready = createMemo(() => state.selection() !== undefined && !gate.locked());

    const menu = createMenu();
    const [marked, setMarked] = createSignal<TableSize | undefined>(undefined);
    const [dialogOpen, setDialogOpen] = createSignal(false);
    let grid: HTMLDivElement | undefined;
    let more: HTMLButtonElement | undefined;
    let pressed: EventTarget | undefined;

    const isMarked = (square: TableSize) => {
        const to = marked();
        return to !== undefined && square.cols <= to.cols && square.rows <= to.rows;
    };
    const focusSquare = (square: TableSize) =>
        grid
            ?.querySelector<HTMLElement>(`[data-size="${squareId(square)}"]`)
            ?.focus({ preventScroll: true });

    const insert = (size: TableSize) => {
        menu.close({ restoreFocus: false });
        focusEditorInput();
        void cmd.insertTableAtCaret(size.rows, size.cols);
    };
    const pick = (at: EventTarget) => {
        const size = SQUARES.find((s) => at instanceof HTMLElement && at.dataset['size'] === squareId(s));
        if (size) insert(size);
    };

    const onGridKey = (e: KeyboardEvent) => {
        const from = marked();
        if (!from || !grid || e.ctrlKey || e.metaKey || e.altKey) return;
        const to = moveInGrid(from, e.key, getComputedStyle(grid).direction === 'rtl');
        if (to === undefined) return;
        e.preventDefault();
        e.stopPropagation();
        if (to === 'leave') more?.focus();
        else focusSquare(to);
    };

    return (
        <div class="nge-layout-menu">
            <button
                class="nge-btn nge-itable"
                type="button"
                aria-label="Insert table"
                title={gate.title('Insert a table')}
                disabled={!ready()}
                {...menu.trigger}
            >
                <span class="nge-itable__icon" aria-hidden="true">▦</span>
                <span class="nge-itable__label">Table</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open()}>
                <div class="nge-layout-menu__list nge-itable__menu" {...menu.list}>
                    <div class="nge-layout-menu__heading" aria-hidden="true">
                        {marked() ? sizeName(marked() as TableSize) : 'Insert Table'}
                    </div>
                    <div
                        ref={grid}
                        class="nge-itable__grid"
                        role="group"
                        aria-label="Columns × rows"
                        onKeyDown={onGridKey}
                        onFocusOut={() => setMarked(undefined)}
                        onPointerDown={(e) => (pressed = e.target)}
                        onPointerUp={(e) => {
                            /* Released on another square: no click follows. */
                            if (pressed !== undefined && pressed !== e.target) pick(e.target);
                            pressed = undefined;
                        }}
                        onClick={(e) => pick(e.target)}
                    >
                        <For each={SQUARES}>
                            {(square) => (
                                <button
                                    role="menuitem"
                                    class="nge-itable__square"
                                    type="button"
                                    data-size={squareId(square)}
                                    data-marked={isMarked(square)}
                                    aria-label={sizeName(square)}
                                    onPointerEnter={() => focusSquare(square)}
                                    onFocusIn={() => setMarked(square)}
                                />
                            )}
                        </For>
                    </div>
                    <div role="separator" class="nge-layout-menu__sep" />
                    <button
                        ref={more}
                        role="menuitem"
                        class="nge-layout-menu__item"
                        type="button"
                        onClick={() => {
                            menu.close({ restoreFocus: false });
                            setDialogOpen(true);
                        }}
                    >
                        <span>Insert Table...</span>
                    </button>
                </div>
            </Show>
            <InsertTableDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
        </div>
    );
};
