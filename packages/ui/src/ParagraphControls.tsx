/**
 * ParagraphControls — toolbar shelf for paragraph-level formatting.
 *
 * Three controls:
 *   1. Indent +/− buttons → `Command::FormatSelection` `IndentMore` /
 *      `IndentLess`, what Ctrl+M / Ctrl+Shift+M post (issue #848): the
 *      engine steps each paragraph of its live selection by 0.5 inch from
 *      the indent it shows; a list item changes its level.
 *   2. Line spacing dropdown → `Command::SetLineSpacing` with a
 *      multiplier (1.0 / 1.15 / 1.5 / 2.0).
 *   3. Paragraph shading swatch → `Command::SetParagraphShading`.
 *      Hex picker + text input; blank clears.
 *
 * Disabled until a SELECTION_CHANGED arrives (engine command paths
 * throw without a caret).
 */
import { createSignal, createMemo, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    formatShortcutLabel,
    withShortcut,
    type Color,
} from '@nge/core';
import { protectionGate } from './protectionGate';
import './ParagraphControls.css';

const SPACINGS: { label: string; value: number }[] = [
    { label: 'Single', value: 1.0 },
    { label: '1.15', value: 1.15 },
    { label: '1.5', value: 1.5 },
    { label: 'Double', value: 2.0 },
];

const SPACING_TITLE = `Line spacing (${(
    [
        ['spacing-single', 'single'],
        ['spacing-one-and-half', '1.5'],
        ['spacing-double', 'double'],
    ] as const
)
    .map(([id, name]) => `${formatShortcutLabel(id)} ${name}`)
    .join(', ')})`;

function hexToColor(hex: string): Color | undefined {
    const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
    if (!m) return undefined;
    const v = parseInt(m[1]!, 16);
    return { r: (v >> 16) & 0xff, g: (v >> 8) & 0xff, b: v & 0xff, a: 255 };
}

export const ParagraphControls: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [spacing, setSpacing] = createSignal(1.0);
    const [shadingHex, setShadingHex] = createSignal('');

    const ready = createMemo(() => state.selection() !== undefined);
    /* Issue #449 - indent / spacing / shading are refused by every
       protection mode (no tracked-change record for paragraph props). */
    const indentGate = protectionGate(state, 'formatSelection');
    const spacingGate = protectionGate(state, 'setLineSpacing');
    const shadingGate = protectionGate(state, 'setParagraphShading');
    /* Story editing v2 (#72) lifted the engine's story-mode gate for
     * every `Command::SetParagraph*` variant this shelf dispatches. */

    const inc = async () => {
        if (!ready()) return;
        await cmd.formatSelection('IndentMore');
    };
    const dec = async () => {
        if (!ready()) return;
        await cmd.formatSelection('IndentLess');
    };
    const applySpacing = async (v: number) => {
        if (!ready()) return;
        setSpacing(v);
        await cmd.setLineSpacing(v);
    };
    const applyShading = async (hex: string) => {
        if (!ready()) return;
        setShadingHex(hex);
        const color = hex.trim() === '' ? undefined : hexToColor(hex);
        await cmd.setParagraphShading(color);
    };
    const clearShading = async () => {
        if (!ready()) return;
        setShadingHex('');
        await cmd.setParagraphShading(undefined);
    };

    return (
        <div class="nge-pcontrols" role="group" aria-label="Paragraph">
            <div class="nge-pcontrols__group" role="group" aria-label="Indent">
                <button
                    class="nge-btn nge-btn--icon nge-pcontrols__icon"
                    type="button"
                    aria-label="Decrease indent"
                    title={indentGate.title(withShortcut('Decrease indent', 'indent-less'))}
                    disabled={!ready() || indentGate.locked()}
                    onClick={() => void dec()}
                >
                    ⇤
                </button>
                <button
                    class="nge-btn nge-btn--icon nge-pcontrols__icon"
                    type="button"
                    aria-label="Increase indent"
                    title={indentGate.title(withShortcut('Increase indent', 'indent-more'))}
                    disabled={!ready() || indentGate.locked()}
                    onClick={() => void inc()}
                >
                    ⇥
                </button>
            </div>

            <label class="nge-pcontrols__field">
                <span class="nge-pcontrols__label" aria-hidden="true">↕</span>
                <select
                    class="nge-pcontrols__select"
                    aria-label="Line spacing"
                    title={spacingGate.title(SPACING_TITLE)}
                    disabled={!ready() || spacingGate.locked()}
                    value={spacing().toString()}
                    onChange={(e) =>
                        void applySpacing(parseFloat(e.currentTarget.value))
                    }
                >
                    {SPACINGS.map((s) => (
                        <option value={s.value.toString()}>{s.label}</option>
                    ))}
                </select>
            </label>

            <div class="nge-pcontrols__group" role="group" aria-label="Paragraph shading">
                <input
                    class="nge-pcontrols__color"
                    type="color"
                    aria-label="Paragraph shading colour"
                    title={shadingGate.title('Paragraph shading colour')}
                    disabled={!ready() || shadingGate.locked()}
                    value={shadingHex() || '#ffffff'}
                    /* `onChange` fires once on commit; `onInput` would
                     * dispatch a SetParagraphShading on every cursor
                     * tick of the continuous picker and flood the
                     * bridge (the same anti-pattern the text/highlight
                     * pickers replaced with a discrete swatch grid). */
                    onChange={(e) => void applyShading(e.currentTarget.value)}
                />
                <button
                    class="nge-btn nge-btn--icon nge-pcontrols__icon"
                    type="button"
                    aria-label="Clear paragraph shading"
                    title={shadingGate.title('Clear paragraph shading')}
                    disabled={!ready() || shadingGate.locked() || shadingHex() === ''}
                    onClick={() => void clearShading()}
                >
                    ⌫
                </button>
            </div>
        </div>
    );
};
