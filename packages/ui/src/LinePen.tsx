/**
 * LinePen — the line a click on an edge draws (issue #657): one of Word's 24
 * line styles, a width and a colour, "Automatic" among them. The editor around
 * it makes the pen (`createLinePen`) and asks it for the line.
 */
import { createSignal, For, type Component } from 'solid-js';
import type { BridgeBorderStroke, BridgeBorderStyle } from '@nge/core';
import { lineStyles } from './borderDraft';
import { MAX_BORDER_EIGHTH_PT, MIN_BORDER_EIGHTH_PT, penWidth } from './borderPen';
import { ColorButton } from './ColorPickers';
import { t } from './language';
import { NumberField } from './NumberField';
import { fromHex, toHex } from './pagePalette';
import './LinePen.css';

/** A pen that starts with the line `opening`. */
export function createLinePen(opening: BridgeBorderStroke) {
    const [style, setStyle] = createSignal(opening.style);
    /** As typed; `penWidth` is what it draws. */
    const [width, setWidth] = createSignal(opening.size_eighth_pt);
    /** `undefined`: automatic. */
    const [color, setColor] = createSignal(opening.color);
    return {
        styles: lineStyles(opening.style),
        style,
        setStyle,
        width,
        setWidth,
        color,
        setColor,
        line: (): BridgeBorderStroke => ({
            style: style(),
            size_eighth_pt: penWidth(width()),
            color: color(),
        }),
    };
}

export interface LinePenProps {
    pen: ReturnType<typeof createLinePen>;
    /** Unique prefix for input ids so two editors can coexist. */
    idPrefix: string;
    /** What a box does not take was typed; it goes back to what the pen has. */
    onRefused: (why: string) => void;
}

export const LinePen: Component<LinePenProps> = (props) => {
    const id = (part: string): string => `${props.idPrefix}-border-${part}`;
    const widthRange = (): string =>
        t('Enter a width from {min} to {max}.', {
            min: MIN_BORDER_EIGHTH_PT,
            max: MAX_BORDER_EIGHTH_PT,
        });
    const colorText = (): string => {
        const color = props.pen.color();
        return color ? toHex(color) : '';
    };
    return (
        <div class="nge-borders__pen">
            <div class="nge-form__row">
                <label class="nge-form__label" for={id('style')}>
                    {t('Style')}
                </label>
                <select
                    id={id('style')}
                    class="nge-form__select"
                    onChange={(e) =>
                        props.pen.setStyle(e.currentTarget.value as BridgeBorderStyle)
                    }
                >
                    <For each={props.pen.styles}>
                        {([style, label]) => (
                            <option value={style} selected={style === props.pen.style()}>
                                {t(label)}
                            </option>
                        )}
                    </For>
                </select>
            </div>

            <div class="nge-form__row">
                <label class="nge-form__label" for={id('width')}>
                    {t('Width')}
                </label>
                <div class="nge-form__inline">
                    <NumberField
                        id={id('width')}
                        class="nge-form__input nge-borders__width"
                        min={MIN_BORDER_EIGHTH_PT}
                        max={MAX_BORDER_EIGHTH_PT}
                        step={1}
                        value={props.pen.width()}
                        onNumber={props.pen.setWidth}
                        onChange={() => {
                            const typed = props.pen.width();
                            if (penWidth(typed) === typed) return;
                            props.onRefused(widthRange());
                            /* What the next OK takes stands in the box. */
                            props.pen.setWidth(penWidth);
                        }}
                        onLeave={() => props.pen.setWidth(penWidth)}
                    />
                    <span class="nge-form__hint">
                        {t('⅛ pt — {n} pt', {
                            n: (penWidth(props.pen.width()) / 8).toFixed(2),
                        })}
                    </span>
                </div>
            </div>

            <div class="nge-form__row">
                <label class="nge-form__label" for={id('color')}>
                    {t('Colour')}
                </label>
                <div class="nge-form__inline">
                    <ColorButton
                        label={t('Border colour')}
                        icon="borders"
                        color={colorText() || undefined}
                        clearLabel={t('Automatic')}
                        automatic={props.pen.color() === undefined}
                        onPick={(color) => props.pen.setColor(color)}
                        onClear={() => props.pen.setColor(undefined)}
                    />
                    {/* Empty is automatic; half a colour changes nothing. */}
                    <input
                        id={id('color')}
                        class="nge-form__input nge-borders__hex"
                        type="text"
                        dir="ltr"
                        placeholder={t('Automatic')}
                        value={colorText()}
                        onInput={(e) => {
                            const text = e.currentTarget.value;
                            const color = fromHex(text);
                            if (color || text.trim() === '') props.pen.setColor(color);
                        }}
                        onChange={(e) => {
                            const text = e.currentTarget.value;
                            if (text.trim() !== '' && !fromHex(text)) {
                                props.onRefused(t('Enter a colour such as #1F4E79.'));
                            }
                            e.currentTarget.value = colorText();
                        }}
                    />
                </div>
            </div>
        </div>
    );
};
