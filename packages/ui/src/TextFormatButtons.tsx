/**
 * TextFormatButtons — Bold / Italic / Strike toolbar toggles, Change Case,
 * Clear All Formatting and the Format Painter (issue #847).
 *
 * Underline lives in its own dropdown (`UnderlineStyleDropdown`) so the
 * five engine-supported variants (Single / Double / Dotted / Dashed /
 * Wavy / None) stay reachable. These three are pure booleans.
 *
 * State source: `attrsAtCaret()` for the resolved value at the caret.
 * `attrsMixed()` flips the visual to "mixed" (partial highlight) when
 * the selection straddles a boundary — Word's convention.
 *
 * Issue #286 — the pressed state only MIRRORS `SELECTION_CHANGED`; a
 * click posts `TOGGLE_FORMATTING` and the engine derives the target
 * from its own live state, so a click racing an in-flight keystroke
 * never toggles against a stale mirror.
 */
import { For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    formatPainterFor,
    formatShortcutLabel,
    useEngine,
    withShortcut,
    type LetterCaseChange,
} from '@nge/core';
import { createMenu } from './createMenu';
import { protectionGate } from './protectionGate';
import './TextFormatButtons.css';

/** Word's Change Case menu; each row is written the way it writes. */
const CASES: readonly (readonly [LetterCaseChange, string])[] = [
    ['Sentence', 'Sentence case.'],
    ['Lower', 'lowercase'],
    ['Upper', 'UPPERCASE'],
    ['EachWord', 'Capitalize Each Word'],
    ['Toggle', 'tOGGLE cASE'],
];

/** Change Case: "Aa" opens the menu; Shift+F3 goes round. */
const ChangeCaseMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'changeCase');
    const menu = createMenu();
    return (
        <div class="nge-tfmt__case">
            <button
                class="nge-btn nge-tfmt__btn nge-tfmt__btn--case"
                type="button"
                aria-label="Change case"
                title={gate.title(withShortcut('Change case', 'change-case'))}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                Aa
            </button>
            <Show when={menu.open()}>
                <ul class="nge-tfmt__menu" {...menu.list}>
                    <For each={CASES}>
                        {([to, label]) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-tfmt__item"
                                    type="button"
                                    onClick={() => {
                                        menu.close();
                                        void cmd.changeCase(to);
                                    }}
                                >
                                    {label}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};

/** The Format Painter: a click copies and arms it for one paint, a double
 *  click keeps it on until Escape or the next click (`formatPainterFor`). */
const FormatPainterButton: Component = () => {
    const state = createEditorState();
    const painter = formatPainterFor(useEngine());
    const gate = protectionGate(state, 'pasteFormatting');
    const on = () => painter.mode() !== 'off';
    const title = () =>
        on()
            ? 'Format Painter is on: select text to paint it, Escape to stop'
            : 'Format Painter: copy the formatting here and paint it on the next selection; ' +
              `double-click to paint several (${formatShortcutLabel('copy-formatting')} copies, ` +
              `${formatShortcutLabel('paste-formatting')} pastes)`;
    return (
        <button
            class="nge-btn nge-tfmt__btn"
            type="button"
            aria-label="Format Painter"
            aria-pressed={on()}
            data-active={on()}
            data-locked={painter.mode() === 'locked'}
            title={gate.title(title())}
            disabled={state.selection() === undefined || gate.locked()}
            /* The second click of a double click belongs to `dblclick`. */
            onClick={(e) => {
                if (e.detail < 2) painter.press();
            }}
            onDblClick={() => painter.lock()}
        >
            <svg class="nge-tfmt__svg" viewBox="0 0 16 16" aria-hidden="true">
                <path d="M8 1.5v4.5M3 6h10v3.5H3zM4 9.5v5h8v-5M7 11.5v3M9.5 11.5v3" />
            </svg>
        </button>
    );
};

export const TextFormatButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const ready = () => state.selection() !== undefined;
    /* Issue #449 - formatting is refused by read-only / comments / forms. */
    const gate = protectionGate(state, 'toggleFormatting');
    const clearGate = protectionGate(state, 'clearFormatting');
    const isBold = () => state.attrsAtCaret()?.bold === true;
    const isItalic = () => state.attrsAtCaret()?.italic === true;
    const isStrike = () => state.attrsAtCaret()?.strike === true;
    const mixedBold = () => state.attrsMixed()?.bold === true;
    const mixedItalic = () => state.attrsMixed()?.italic === true;
    const mixedStrike = () => state.attrsMixed()?.strike === true;

    return (
        <div class="nge-tfmt" role="group" aria-label="Text formatting">
            <button
                class="nge-btn nge-tfmt__btn nge-tfmt__btn--bold"
                type="button"
                aria-label="Bold"
                aria-pressed={isBold()}
                data-active={isBold()}
                data-mixed={mixedBold()}
                disabled={!ready() || gate.locked()}
                title={gate.title(withShortcut('Bold', 'bold'))}
                onClick={() => void cmd.toggleFormatting('Bold')}
            >
                B
            </button>
            <button
                class="nge-btn nge-tfmt__btn nge-tfmt__btn--italic"
                type="button"
                aria-label="Italic"
                aria-pressed={isItalic()}
                data-active={isItalic()}
                data-mixed={mixedItalic()}
                disabled={!ready() || gate.locked()}
                title={gate.title(withShortcut('Italic', 'italic'))}
                onClick={() => void cmd.toggleFormatting('Italic')}
            >
                I
            </button>
            <button
                class="nge-btn nge-tfmt__btn nge-tfmt__btn--strike"
                type="button"
                aria-label="Strikethrough"
                aria-pressed={isStrike()}
                data-active={isStrike()}
                data-mixed={mixedStrike()}
                disabled={!ready() || gate.locked()}
                title={gate.title(withShortcut('Strikethrough', 'strike'))}
                onClick={() => void cmd.toggleFormatting('Strike')}
            >
                S
            </button>
            <ChangeCaseMenu />
            <button
                class="nge-btn nge-tfmt__btn"
                type="button"
                aria-label="Clear all formatting"
                disabled={!ready() || clearGate.locked()}
                title={clearGate.title(
                    `Clear all formatting (${formatShortcutLabel('clear-character')}: characters only, ` +
                        `${formatShortcutLabel('clear-paragraph')}: paragraph only)`,
                )}
                onClick={() => void cmd.clearFormatting('All')}
            >
                <svg class="nge-tfmt__svg" viewBox="0 0 16 16" aria-hidden="true">
                    <path d="M1.5 12 5.5 2h1l2.4 6M3 8.5h4.5" />
                    <path d="m8 12.5 4-4 3 3-3 3H9.5zM10 10.5l3 3" />
                </svg>
            </button>
            <FormatPainterButton />
        </div>
    );
};
