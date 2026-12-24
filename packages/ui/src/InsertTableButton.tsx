/**
 * InsertTableButton — Word's Insert > Table (issue #1049): a grid of squares,
 * one table size each, and a dialog for a larger one. The table goes where the
 * ENGINE's caret is (`INSERT_TABLE_AT_CARET`, issue #600).
 *
 * The marked square is the one with the focus: the pointer moves it, the arrow
 * keys move it, and a screen reader says its size. Below it the selected text
 * becomes a table (issue #920).
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type TextFieldsReport } from '@nge/core';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { InsertTableDialog } from './InsertTableDialog';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { readFields } from './SeparatorSelect';
import { GRID, moveInGrid, sizeName, type TableSize } from './tableSizeModel';
import { TextToTableDialog } from './TextToTableDialog';
import './InsertTableButton.css';

const SQUARES: readonly TableSize[] = Array.from({ length: GRID.cols * GRID.rows }, (_, i) => ({
    cols: (i % GRID.cols) + 1,
    rows: Math.floor(i / GRID.cols) + 1,
}));

const squareId = ({ cols, rows }: TableSize) => `${cols}x${rows}`;

export const InsertTableButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'insertTableAtCaret');
    /* A new table is a recorded change, text made into one is not: the row has
     * a gate of its own. */
    const convertGate = protectionGate(state, 'convertTextToTable');
    const ready = createMemo(() => state.selection() !== undefined && !gate.locked());

    const menu = createMenu();
    const [marked, setMarked] = createSignal<TableSize | undefined>(undefined);
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const [converting, setConverting] = createSignal<TextFieldsReport>();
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

    const notConverted = () => {
        const refused = convertGate.refusal();
        if (refused !== undefined) return refused.title;
        const text = state.selectionKind()?.kind === 'LINEAR' && state.selectionWords() !== undefined;
        return text ? untrackedReason(state) : t('Select the text to convert first');
    };
    const convert = async () => {
        menu.close({ restoreFocus: false });
        setConverting(await readFields(cmd));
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
        <div class="nge-menu-button">
            <button
                class="nge-btn nge-itable"
                type="button"
                aria-label={t('Insert table')}
                title={gate.title(t('Insert a table'))}
                disabled={!ready()}
                {...menu.trigger}
            >
                <Icon name="table" />
                <span class="nge-btn__word">{t('Table')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <div class="nge-menu nge-itable__menu" {...menu.list}>
                    <div class="nge-menu__heading" aria-hidden="true">
                        {marked() ? sizeName(marked() as TableSize) : t('Insert Table')}
                    </div>
                    <div
                        ref={grid}
                        class="nge-itable__grid"
                        role="group"
                        aria-label={t('Columns × rows')}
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
                    <div role="separator" class="nge-menu__separator" />
                    <button
                        ref={more}
                        role="menuitem"
                        class="nge-menu__item"
                        type="button"
                        onClick={() => {
                            menu.close({ restoreFocus: false });
                            setDialogOpen(true);
                        }}
                    >
                        <span>{t('Insert Table...')}</span>
                    </button>
                    <button
                        role="menuitem"
                        class="nge-menu__item"
                        type="button"
                        disabled={notConverted() !== undefined}
                        title={notConverted()}
                        onClick={() => void convert()}
                    >
                        <span>{t('Convert Text to Table...')}</span>
                    </button>
                </div>
            </Show>
            <InsertTableDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
            <TextToTableDialog fields={converting()} onClose={() => setConverting(undefined)} />
        </div>
    );
};
