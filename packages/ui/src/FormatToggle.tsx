/**
 * FormatToggle — one switch of text formatting: bold, strike, superscript, …
 *
 * Issue #286 — the pressed look only MIRRORS `SELECTION_CHANGED`; a click
 * posts `TOGGLE_FORMATTING` and the engine derives the target from its own
 * live state, so a click racing an in-flight keystroke never toggles against
 * a stale mirror. A selection that has it in part is hatched (`mixed`).
 */
import { type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withShortcut,
    type AttrsMixed,
    type FormatShortcutId,
    type FormattingToggle,
    type TextAttrs,
} from '@nge/core';
import { Icon, type IconName } from './icons';
import { protectionGate } from './protectionGate';

export interface FormatToggleProps {
    attr: FormattingToggle;
    label: string;
    icon: IconName;
    /** Its key, for the tooltip. */
    shortcut: FormatShortcutId;
    on: (attrs: TextAttrs) => boolean;
    mixed?: (mixed: AttrsMixed) => boolean;
    class?: string;
}

export const FormatToggle: Component<FormatToggleProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - formatting is refused by read-only / comments / forms. */
    const gate = protectionGate(state, 'toggleFormatting');
    const isOn = () => {
        const attrs = state.attrsAtCaret();
        return attrs !== undefined && props.on(attrs);
    };
    const isMixed = () => {
        const mixed = state.attrsMixed();
        return mixed !== undefined && props.mixed?.(mixed) === true;
    };
    return (
        <button
            class={`nge-btn nge-btn--icon ${props.class ?? ''}`}
            type="button"
            aria-label={props.label}
            aria-pressed={isMixed() ? 'mixed' : isOn()}
            data-active={isOn()}
            data-mixed={isMixed()}
            disabled={state.selection() === undefined || gate.locked()}
            title={gate.title(withShortcut(props.label, props.shortcut))}
            onClick={() => void cmd.toggleFormatting(props.attr)}
        >
            <Icon name={props.icon} />
        </button>
    );
};
