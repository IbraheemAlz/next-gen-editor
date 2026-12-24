/**
 * The character tools of the Home tab: Bold / Italic, Strikethrough, Change
 * Case, Clear All Formatting, larger / smaller, and the Format Painter
 * (issues #847 / #863).
 *
 * Underline lives in its own dropdown (`UnderlineStyleDropdown`) so the
 * five engine-supported variants (Single / Double / Dotted / Dashed /
 * Wavy / None) stay reachable.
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
import { FormatToggle } from './FormatToggle';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './TextFormatButtons.css';

export const BoldItalicButtons: Component = () => (
    <>
        <FormatToggle
            attr="Bold"
            label={t('Bold')}
            icon="bold"
            shortcut="bold"
            class="nge-tfmt__btn nge-tfmt__btn--bold"
            on={(a) => a.bold}
            mixed={(m) => m.bold}
        />
        <FormatToggle
            attr="Italic"
            label={t('Italic')}
            icon="italic"
            shortcut="italic"
            class="nge-tfmt__btn nge-tfmt__btn--italic"
            on={(a) => a.italic}
            mixed={(m) => m.italic}
        />
    </>
);

export const StrikeButton: Component = () => (
    <FormatToggle
        attr="Strike"
        label={t('Strikethrough')}
        icon="strike"
        shortcut="strike"
        on={(a) => a.strike}
        mixed={(m) => m.strike}
    />
);

/** Word's list of sizes, one step up or down (issue #848). */
export const FontStepButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'formatSelection');
    const disabled = () => state.selection() === undefined || gate.locked();
    return (
        <>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Grow font')}
                title={gate.title(withShortcut(t('Increase font size'), 'font-larger'))}
                disabled={disabled()}
                data-nge-again
                onClick={() => void cmd.formatSelection('FontLarger')}
            >
                <Icon name="font-larger" />
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Shrink font')}
                title={gate.title(withShortcut(t('Decrease font size'), 'font-smaller'))}
                disabled={disabled()}
                data-nge-again
                onClick={() => void cmd.formatSelection('FontSmaller')}
            >
                <Icon name="font-smaller" />
            </button>
        </>
    );
};

/** Word's Change Case menu; each row is written the way it writes. */
const CASES: readonly (readonly [LetterCaseChange, string])[] = [
    ['Sentence', 'Sentence case.'],
    ['Lower', 'lowercase'],
    ['Upper', 'UPPERCASE'],
    ['EachWord', 'Capitalize Each Word'],
    ['Toggle', 'tOGGLE cASE'],
];

/** Change Case: "Aa" opens the menu; Shift+F3 goes round. */
export const ChangeCaseMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'changeCase');
    const menu = createMenu();
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Change case')}
                title={gate.title(withShortcut(t('Change case'), 'change-case'))}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="change-case" />
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={CASES}>
                        {([to, label]) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => {
                                        menu.close();
                                        void cmd.changeCase(to);
                                    }}
                                >
                                    {t(label)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};

export const ClearFormattingButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'clearFormatting');
    return (
        <button
            class="nge-btn nge-btn--icon"
            type="button"
            aria-label={t('Clear all formatting')}
            disabled={state.selection() === undefined || gate.locked()}
            title={gate.title(
                t(
                    'Clear all formatting ({characters}: characters only, {paragraph}: paragraph only)',
                    {
                        characters: formatShortcutLabel('clear-character') ?? '',
                        paragraph: formatShortcutLabel('clear-paragraph') ?? '',
                    },
                ),
            )}
            onClick={() => void cmd.clearFormatting('All')}
        >
            <Icon name="clear-formatting" />
        </button>
    );
};

/** The Format Painter: a click copies and arms it for one paint, a double
 *  click keeps it on until Escape or the next click (`formatPainterFor`). */
export const FormatPainterButton: Component = () => {
    const state = createEditorState();
    const painter = formatPainterFor(useEngine());
    const gate = protectionGate(state, 'pasteFormatting');
    const on = () => painter.mode() !== 'off';
    const title = () =>
        on()
            ? t('Format Painter is on: select text to paint it, Escape to stop')
            : t(
                  'Format Painter: copy the formatting here and paint it on the next selection; ' +
                      'double-click to paint several ({copy} copies, {paste} pastes)',
                  {
                      copy: formatShortcutLabel('copy-formatting') ?? '',
                      paste: formatShortcutLabel('paste-formatting') ?? '',
                  },
              );
    return (
        <button
            class="nge-btn nge-btn--icon nge-tfmt__painter"
            type="button"
            aria-label={t('Format Painter')}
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
            <Icon name="painter" />
        </button>
    );
};
