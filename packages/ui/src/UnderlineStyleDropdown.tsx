/**
 * UnderlineStyleDropdown — toolbar combo: U button + style picker chevron.
 *
 * Click the U button → toggle Single underline.
 * Click the chevron → popover with 5 styles: Single / Double / Dotted /
 * Dashed / Wavy. All five round-trip through `Command::ApplyFormatting`
 * with the `UnderlineStyle` enum (`common.rs:174`).
 *
 * Before this component lived, only `Single` was reachable from the UI.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withShortcut,
    type UnderlineStyle,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { underlineShown } from './underlineShown';
import './UnderlineStyleDropdown.css';

export const UNDERLINE_STYLES = [
    { value: 'Single', label: 'Single', line: 'solid' },
    { value: 'Double', label: 'Double', line: 'double' },
    { value: 'Dotted', label: 'Dotted', line: 'dotted' },
    { value: 'Dashed', label: 'Dashed', line: 'dashed' },
    { value: 'Wavy', label: 'Wavy', line: 'wavy' },
] as const satisfies readonly { value: UnderlineStyle; label: string; line: string }[];

export interface UnderlineStyleDropdownProps {
    /** Default style applied when the U button is clicked directly. */
    defaultStyle?: UnderlineStyle;
}

/** Spaces: what one sees is the line under them. */
const SAMPLE = '\u00a0'.repeat(20);

export const UnderlineStyleDropdown: Component<UnderlineStyleDropdownProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #682 - the shared menu primitive (focus, arrow keys, Escape). */
    const menu = createMenu();
    const [lastStyle, setLastStyle] = createSignal<UnderlineStyle>(
        props.defaultStyle ?? 'Single',
    );

    /* Issue #449 - formatting is refused by read-only / comments / forms. */
    const gate = protectionGate(state, 'toggleFormatting', 'setUnderline');

    const isActive = () => {
        const attrs = state.attrsAtCaret();
        return attrs ? attrs.underline !== 'None' : false;
    };
    const isMixed = () => state.attrsMixed()?.underline === true;
    const shown = () => underlineShown(state.attrsAtCaret(), isMixed());

    /* Issue #286 — engine-side toggle; `lastStyle` is what turns ON. */
    const applyToggle = async () => {
        await cmd.toggleFormatting('Underline', lastStyle());
    };

    const choose = async (style: UnderlineStyle) => {
        /* `None` is a clear, not a style pick — keep the prior
         * `lastStyle` so the next U-button click re-applies the
         * user's last real choice instead of dispatching another
         * no-op `None`. */
        if (style !== 'None') {
            setLastStyle(style);
        }
        menu.close();
        await cmd.setUnderline(style);
    };

    return (
        <div class="nge-split">
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Underline')}
                aria-pressed={isMixed() ? 'mixed' : isActive()}
                data-active={isActive()}
                data-mixed={isMixed()}
                disabled={gate.locked()}
                title={gate.title(withShortcut(t('Underline'), 'underline'))}
                onClick={() => void applyToggle()}
            >
                <Icon name="underline" />
            </button>
            <button
                class="nge-btn nge-split__arrow"
                type="button"
                aria-label={t('Underline style')}
                disabled={gate.locked()}
                title={gate.title(t('Underline style'))}
                {...menu.trigger}
            >
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu nge-underline__menu" {...menu.list}>
                    <For each={UNDERLINE_STYLES}>
                        {(s) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={shown() === s.value}
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => void choose(s.value)}
                                >
                                    {t(s.label)}
                                    <span
                                        class="nge-menu__aside nge-underline__preview"
                                        style={{ 'text-decoration-style': s.line }}
                                        aria-hidden="true"
                                    >
                                        {SAMPLE}
                                    </span>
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
                            onClick={() => void choose('None')}
                        >
                            {t('Clear underline')}
                        </button>
                    </li>
                </ul>
            </Show>
        </div>
    );
};
