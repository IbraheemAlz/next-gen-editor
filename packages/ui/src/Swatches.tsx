/**
 * A row of colours of a dialog that sends what was picked with everything else
 * (the style dialog, issue #1348; the Font dialog's colour of an underline,
 * issue #1208): one of `colors`, the one it opened with first where they have
 * none like it, or none of them, a button with words in front of the row.
 */
import { For, type Component } from 'solid-js';
import './Swatches.css';

/** Small fixed swatch row — the discrete-palette discipline from
 *  ColorPickers.tsx (one dispatch per commit, no continuous wheel). */
export const TEXT_SWATCHES: readonly string[] = [
    '#000000', '#666666', '#980000', '#ff0000',
    '#ff9900', '#38761d', '#1155cc', '#9900ff',
];

export const Swatches: Component<{
    id: string;
    label: string;
    /** What they are sent with: a literal where the row is used,
     *  `tools/parity` reads it there. */
    'data-nge-command': 'APPLY_FORMATTING_PATCHES' | 'MODIFY_STYLE';
    none: { value: string; label: string };
    colors: readonly string[];
    opened: string | undefined;
    value: string | undefined;
    disabled?: boolean;
    onPick: (value: string) => void;
}> = (props) => {
    const colors = (): readonly string[] => {
        const own = props.opened;
        const known = own === undefined || own === props.none.value || props.colors.includes(own);
        return known ? props.colors : [own, ...props.colors];
    };
    return (
        <div class="nge-form__row">
            <span class="nge-form__label" id={`${props.id}-label`}>
                {props.label}
            </span>
            <div class="nge-swatches" role="group" aria-labelledby={`${props.id}-label`}>
                <button
                    class="nge-btn nge-btn--sm"
                    type="button"
                    disabled={props.disabled}
                    aria-pressed={props.value === props.none.value}
                    data-active={props.value === props.none.value}
                    {...{ 'data-nge-command': props['data-nge-command'] }}
                    onClick={() => props.onPick(props.none.value)}
                >
                    {props.none.label}
                </button>
                <For each={colors()}>
                    {(color) => (
                        <button
                            class="nge-swatches__color"
                            type="button"
                            disabled={props.disabled}
                            aria-label={color}
                            aria-pressed={props.value === color}
                            title={color}
                            style={{ background: color }}
                            data-active={props.value === color}
                            onClick={() => props.onPick(color)}
                        />
                    )}
                </For>
            </div>
        </div>
    );
};
