/**
 * ColorPickers — the highlight and the text colour. `ColorButton` is the one
 * button behind them and the paragraph's shading (issue #863): an icon over a
 * bar of the colour, and a palette with a hex box.
 *
 * Each click on a swatch and each Enter in the hex box is exactly one command
 * (an `<input type="color">` wheel sent one per mouse move and flooded the
 * worker). The bar shows the colour at the caret; the highlight shows the last
 * one used where the text has none.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createPopover } from './createPopover';
import { Chevron, Icon, type IconName } from './icons';
import { t } from './language';
import { protectionGate, type ProtectionGate } from './protectionGate';
import './ColorPickers.css';

export const TEXT_SWATCHES: readonly string[] = [
    '#000000', '#434343', '#666666', '#999999', '#b7b7b7', '#cccccc', '#d9d9d9', '#ffffff',
    '#980000', '#ff0000', '#ff9900', '#ffff00', '#00ff00', '#00ffff', '#4a86e8', '#0000ff',
    '#9900ff', '#ff00ff', '#e6b8af', '#f4cccc', '#fce5cd', '#fff2cc', '#d9ead3', '#d0e0e3',
    '#cfe2f3', '#d9d2e9', '#ead1dc', '#dd7e6b', '#ea9999', '#f9cb9c', '#ffe599', '#b6d7a8',
];

const HIGHLIGHT_SWATCHES: readonly string[] = [
    '#ffff00', '#00ff00', '#00ffff', '#ff00ff', '#0000ff', '#ff0000', '#000080', '#008000',
    '#800080', '#800000', '#808000', '#008080', '#c0c0c0', '#808080', '#ffffff', '#000000',
];

type Rgb = readonly [number, number, number];

function hexToRgb(hex: string): Rgb | null {
    const m = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(hex.trim());
    if (!m) return null;
    let h = m[1]!;
    if (h.length === 3) h = h.split('').map((c) => c + c).join('');
    const v = parseInt(h, 16);
    return [(v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff];
}

function rgbToHex(c: { r: number; g: number; b: number }): string {
    const h = (n: number) => n.toString(16).padStart(2, '0');
    return `#${h(c.r)}${h(c.g)}${h(c.b)}`;
}

export interface ColorButtonProps {
    /** Name of the button and of its palette. */
    label: string;
    title?: string;
    icon: IconName;
    swatches: readonly string[];
    /** `#rrggbb` on the bar and in the hex box; `undefined`: none. */
    color: string | undefined;
    /** The button that takes the colour away. */
    clearLabel: string;
    disabled?: boolean;
    gate: ProtectionGate;
    onPick: (rgb: Rgb, hex: string) => void;
    onClear: () => void;
}

export const ColorButton: Component<ColorButtonProps> = (props) => {
    const state = createEditorState();
    const popover = createPopover();

    /* The document has the focus again before the command goes out: typing
       goes on there (issues #35 / #49). */
    const pick = (hex: string) => {
        const rgb = hexToRgb(hex);
        if (!rgb) return;
        popover.close();
        props.onPick(rgb, hex);
    };

    return (
        <div class="nge-color">
            <button
                class="nge-btn nge-color__trigger"
                type="button"
                aria-label={props.label}
                title={props.gate.title(props.title ?? props.label)}
                disabled={
                    state.selection() === undefined || props.disabled || props.gate.locked()
                }
                {...popover.trigger}
            >
                <span class="nge-color__face">
                    <Icon name={props.icon} />
                    <span
                        class="nge-color__bar"
                        style={{ background: props.color ?? 'transparent' }}
                        aria-hidden="true"
                    />
                </span>
                <Chevron />
            </button>
            <Show when={popover.open()}>
                <Palette
                    {...props}
                    box={popover.box}
                    onHex={pick}
                    onClear={() => {
                        popover.close();
                        props.onClear();
                    }}
                />
            </Show>
        </div>
    );
};

const Palette: Component<
    ColorButtonProps & {
        box: ReturnType<typeof createPopover>['box'];
        onHex: (hex: string) => void;
    }
> = (props) => {
    const [draft, setDraft] = createSignal(props.color ?? '');
    return (
        <div class="nge-popover nge-color__popover" aria-label={props.label} {...props.box}>
            <div class="nge-color__grid" role="grid">
                <For each={props.swatches}>
                    {(swatch) => (
                        <button
                            class="nge-color__cell"
                            type="button"
                            role="gridcell"
                            aria-label={swatch}
                            title={swatch}
                            style={{ background: swatch }}
                            data-active={swatch === props.color?.toLowerCase()}
                            onClick={() => props.onHex(swatch)}
                        />
                    )}
                </For>
            </div>
            <div class="nge-color__hexrow">
                <label class="nge-color__hexlabel">
                    {t('Hex')}
                    <input
                        class="nge-color__hexinput"
                        type="text"
                        dir="ltr"
                        spellcheck={false}
                        autocomplete="off"
                        value={draft()}
                        onInput={(e) => setDraft(e.currentTarget.value)}
                        onKeyDown={(e) => {
                            if (e.key !== 'Enter') return;
                            e.preventDefault();
                            props.onHex(draft());
                        }}
                    />
                </label>
                <button class="nge-btn nge-btn--sm" type="button" onClick={() => props.onClear()}>
                    {props.clearLabel}
                </button>
            </div>
        </div>
    );
};

export const ColorPickers: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - colour is APPLY_FORMATTING: read-only / comments / forms
       protection refuse it, so the triggers lock instead of toasting. */
    const gate = protectionGate(state, 'setColor', 'setHighlight');
    const [lastHighlight, setLastHighlight] = createSignal('#ffff00');
    const highlight = () => {
        const color = state.attrsAtCaret()?.bg_color;
        return color ? rgbToHex(color) : lastHighlight();
    };
    const text = () => {
        const color = state.attrsAtCaret()?.color;
        return color ? rgbToHex(color) : '#000000';
    };
    return (
        <>
            <ColorButton
                label={t('Highlight colour')}
                icon="highlight"
                swatches={HIGHLIGHT_SWATCHES}
                color={highlight()}
                clearLabel={t('Clear')}
                gate={gate}
                onPick={([r, g, b], hex) => {
                    setLastHighlight(hex);
                    void cmd.setHighlight(r, g, b);
                }}
                onClear={() => void cmd.setHighlight(0, 0, 0, 0)}
            />
            <ColorButton
                label={t('Text colour')}
                icon="text-color"
                swatches={TEXT_SWATCHES}
                color={text()}
                clearLabel={t('Reset')}
                gate={gate}
                onPick={([r, g, b]) => void cmd.setColor(r, g, b)}
                onClear={() => void cmd.setColor(0, 0, 0)}
            />
        </>
    );
};
