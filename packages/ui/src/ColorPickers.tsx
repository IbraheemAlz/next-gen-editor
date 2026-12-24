/**
 * ColorPickers — the highlight and the text colour. `ColorButton` is the one
 * button behind them, the paragraph's shading (issue #863) and the line of a
 * border (issue #938): an icon over a bar of the colour, and the palette of the
 * document's theme with a hex box. Only the highlight has colours of its own.
 *
 * Each click on a swatch and each Enter in the hex box is exactly one command
 * (an `<input type="color">` wheel sent one per mouse move and flooded the
 * worker). The bar shows the colour at the caret; the highlight shows the last
 * one used where the text has none. The text's first colour is Word's
 * "Automatic" (issue #1070): black or white by what the text stands on, over
 * whatever its style says.
 */
import { createSignal, For, Show, untrack, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type Color,
    type ThemeColor,
} from '@nge/core';
import { ColorPalette } from './ColorPalette';
import { createPopover } from './createPopover';
import { Chevron, Icon, type IconName } from './icons';
import { t } from './language';
import { AUTOMATIC_COLOR, fromHex, toHex } from './pagePalette';
import { protectionGate, type ProtectionGate } from './protectionGate';
import './ColorPickers.css';

export const HIGHLIGHT_SWATCHES: readonly string[] = [
    '#ffff00', '#00ff00', '#00ffff', '#ff00ff', '#0000ff', '#ff0000', '#000080', '#008000',
    '#800080', '#800000', '#808000', '#008080', '#c0c0c0', '#808080', '#ffffff', '#000000',
];

/** As typed: `#rrggbb`, `rrggbb` or the short `#rgb`. */
function typedColor(text: string): Color | undefined {
    const short = /^#?([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(text.trim());
    return fromHex(short ? short.slice(1).map((c) => c + c).join('') : text);
}

export interface ColorButtonProps {
    /** Name of the button and of its palette. */
    label: string;
    title?: string;
    icon: IconName;
    /** Colours of its own instead of the palette. */
    swatches?: readonly string[];
    /** `#rrggbb` on the bar and in the hex box; `undefined`: none. */
    color: string | undefined;
    /** The button that takes the colour away. */
    clearLabel: string;
    /** It is the first row, above the colours, and says whether it is what
     *  the text has. */
    automatic?: boolean | undefined;
    disabled?: boolean;
    /** Absent in a dialog, which stands over the document: there the button
     *  keeps the focus. */
    gate?: ProtectionGate;
    /** `theme`: the place of the document's theme that was picked. */
    onPick: (color: Color, theme?: ThemeColor) => void;
    onClear: () => void;
}

export const ColorButton: Component<ColorButtonProps> = (props) => {
    const state = createEditorState();
    const popover = createPopover({
        /* Escape is the box's while the focus is in it, else the dialog's. */
        onOpen: (box) => {
            if (props.gate) return;
            const start = box.querySelector<HTMLElement>('[aria-checked="true"], button');
            start?.focus();
        },
        escapeTo: untrack(() => props.gate) ? 'document' : 'trigger',
    });
    const locked = () =>
        props.gate !== undefined && (state.selection() === undefined || props.gate.locked());

    const title = () => {
        const name = props.title ?? props.label;
        return props.gate?.title(name) ?? name;
    };

    /* The document has the focus again before the command goes out: typing
       goes on there (issues #35 / #49). */
    const done = () => popover.close(props.gate ? 'document' : 'trigger');

    return (
        <div class="nge-color">
            <button
                class="nge-btn nge-color__trigger"
                type="button"
                aria-label={props.label}
                title={title()}
                disabled={props.disabled || locked()}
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
                    onPick={(color, theme) => {
                        done();
                        props.onPick(color, theme);
                    }}
                    onClear={() => {
                        done();
                        props.onClear();
                    }}
                />
            </Show>
        </div>
    );
};

const Palette: Component<
    ColorButtonProps & { box: ReturnType<typeof createPopover>['box'] }
> = (props) => {
    const shown = () => (props.automatic ? undefined : props.color?.toLowerCase());
    const [draft, setDraft] = createSignal(untrack(shown) ?? '');
    const [problem, setProblem] = createSignal('');
    const pick = (text: string, theme?: ThemeColor) => {
        const color = typedColor(text);
        if (color) props.onPick(color, theme);
        else setProblem(t('Enter a colour such as #1F4E79.'));
    };
    return (
        <div class="nge-popover nge-color__popover" aria-label={props.label} {...props.box}>
            <Show when={props.automatic !== undefined}>
                <button
                    class="nge-btn nge-color__automatic"
                    type="button"
                    aria-pressed={props.automatic}
                    data-active={props.automatic}
                    onClick={() => props.onClear()}
                >
                    <span
                        class="nge-color__ink"
                        style={{ background: '#000000' }}
                        aria-hidden="true"
                    />
                    {props.clearLabel}
                </button>
            </Show>
            <Show
                when={props.swatches}
                fallback={
                    <ColorPalette hex={shown()} onPick={(c) => pick(c.hex, c.theme)} />
                }
            >
                {(own) => (
                    <div class="nge-color__grid" role="grid">
                        <For each={own()}>
                            {(swatch) => (
                                <button
                                    class="nge-color__cell"
                                    type="button"
                                    role="gridcell"
                                    aria-label={swatch}
                                    title={swatch}
                                    style={{ background: swatch }}
                                    data-active={swatch === shown()}
                                    onClick={() => pick(swatch)}
                                />
                            )}
                        </For>
                    </div>
                )}
            </Show>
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
                        onInput={(e) => {
                            setDraft(e.currentTarget.value);
                            setProblem('');
                        }}
                        onKeyDown={(e) => {
                            if (e.key !== 'Enter') return;
                            e.preventDefault();
                            pick(draft());
                        }}
                    />
                </label>
                <Show when={props.automatic === undefined}>
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={() => props.onClear()}
                    >
                        {props.clearLabel}
                    </button>
                </Show>
            </div>
            <Show when={problem()}>
                <p class="nge-form__message" role="alert">
                    {problem()}
                </p>
            </Show>
        </div>
    );
};

export const ColorPickers: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - colour is APPLY_FORMATTING: read-only / comments / forms
       protection refuse it, so the triggers lock instead of toasting. */
    const gate = protectionGate(state, 'setColor', 'setTextThemeColor', 'setHighlight');
    const [lastHighlight, setLastHighlight] = createSignal('#ffff00');
    const highlight = () => {
        const color = state.attrsAtCaret()?.bg_color;
        return color ? toHex(color) : lastHighlight();
    };
    const text = () => {
        const color = state.attrsAtCaret()?.color;
        return color ? toHex(color) : '#000000';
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
                onPick={(color) => {
                    setLastHighlight(toHex(color));
                    void cmd.setHighlight(color.r, color.g, color.b);
                }}
                onClear={() => void cmd.setHighlight(0, 0, 0, 0)}
            />
            <ColorButton
                label={t('Text colour')}
                icon="text-color"
                color={text()}
                clearLabel={t('Automatic')}
                automatic={state.attrsAtCaret()?.color_automatic ?? false}
                gate={gate}
                onPick={({ r, g, b }, theme) =>
                    void (theme ? cmd.setTextThemeColor(theme) : cmd.setColor(r, g, b))
                }
                onClear={() => {
                    const { r, g, b, a } = AUTOMATIC_COLOR;
                    void cmd.setColor(r, g, b, a);
                }}
            />
        </>
    );
};
