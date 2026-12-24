/**
 * ColorPalette — the one palette of the editor (issue #938): the colours of
 * the document's own theme with five shades of each, and the standard ones.
 * The page, the text, a paragraph's shading and its lines take their colour
 * here. One command per pick; the colour in use is checked; the arrows move by
 * row and column.
 *
 * In a menu its colours are items of that menu (`createMenu` knows them), in a
 * popover each of the two groups is one stop of the Tab key.
 */
import { createMemo, For, type Component } from 'solid-js';
import { createThemeColors } from '@nge/core';
import { t } from './language';
import {
    gridStep,
    PALETTE_COLUMNS,
    standardPalette,
    themePalette,
    type PaletteColor,
} from './pagePalette';
import './ColorPalette.css';

export interface ColorPaletteProps {
    /** `#rrggbb` of the colour in use; `undefined`: none of these. */
    hex: string | undefined;
    inMenu?: boolean;
    onPick: (color: PaletteColor) => void;
}

export const ColorPalette: Component<ColorPaletteProps> = (props) => {
    const swatches = createThemeColors();
    const theme = createMemo(() => themePalette(swatches()));
    const standard = createMemo(standardPalette);
    /* One palette, one checked item: a colour that is in it twice (Orange)
       is checked where it comes first. */
    const checked = createMemo(() =>
        [...theme(), ...standard()].find((c) => c.hex === props.hex),
    );

    const onKey = (e: KeyboardEvent & { currentTarget: HTMLElement }) => {
        const items = Array.from(e.currentTarget.querySelectorAll<HTMLElement>('button'));
        const at = items.indexOf(e.target as HTMLElement);
        const rtl = getComputedStyle(e.currentTarget).direction === 'rtl';
        const to = gridStep(e.key, at, items.length, PALETTE_COLUMNS, rtl);
        /* Past the first / last row a menu's own arrows go on. */
        if (at < 0 || to === undefined) return;
        e.preventDefault();
        e.stopPropagation();
        items[to]?.focus();
    };

    const Group: Component<{ label: string; colors: readonly PaletteColor[] }> = (group) => {
        /** The one colour of the group the Tab key stops at. */
        const stop = () => group.colors.find((c) => c === checked()) ?? group.colors[0];
        return (
            <>
                <div class="nge-palette__heading" aria-hidden="true">
                    {group.label}
                </div>
                <div
                    class="nge-palette__grid"
                    role={props.inMenu ? 'group' : 'radiogroup'}
                    aria-label={group.label}
                    onKeyDown={onKey}
                >
                    <For each={group.colors}>
                        {(c) => (
                            <button
                                class="nge-palette__color"
                                type="button"
                                role={props.inMenu ? 'menuitemradio' : 'radio'}
                                aria-checked={c === checked()}
                                aria-label={c.name}
                                title={c.name}
                                tabIndex={props.inMenu || c === stop() ? 0 : -1}
                                style={{ 'background-color': c.hex }}
                                onClick={() => props.onPick(c)}
                            />
                        )}
                    </For>
                </div>
            </>
        );
    };

    return (
        <>
            <Group label={t('Theme Colors')} colors={theme()} />
            <Group label={t('Standard Colors')} colors={standard()} />
        </>
    );
};
