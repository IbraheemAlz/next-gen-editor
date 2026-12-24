/**
 * The colours the palettes offer (issues #860 / #938), as Word for the web
 * shows them: ten colours of the document's theme, five shades of each, and
 * ten standard colours. What the theme's colours are is the engine's answer
 * (`createThemeColors`); here they get their names.
 */
import type { Color, ThemeColor, ThemeSwatch } from '@nge/core';
import { t } from './language';

export interface PaletteColor {
    /** `#rrggbb`, lower case. */
    hex: string;
    /** In the language of the interface. */
    name: string;
    /** The place of the theme it is; absent for any other colour. */
    theme?: ThemeColor;
}

export const PALETTE_COLUMNS = 10;

/** Up to which hue (in degrees) a colour is called what. */
const HUES: readonly (readonly [number, string])[] = [
    [15, 'Red'],
    [40, 'Orange'],
    [52, 'Gold'],
    [68, 'Yellow'],
    [165, 'Green'],
    [200, 'Teal'],
    [255, 'Blue'],
    [320, 'Purple'],
    [345, 'Pink'],
    [360, 'Red'],
];

/** What a person calls a colour, as far as the name of a swatch needs it. */
export function colorWord({ r, g, b }: Color): string {
    const high = Math.max(r, g, b);
    const low = Math.min(r, g, b);
    const span = high - low;
    if (span < 16) return low > 245 ? t('White') : high < 10 ? t('Black') : t('Gray');
    const sixth =
        high === r ? (g - b) / span : high === g ? 2 + (b - r) / span : 4 + (r - g) / span;
    const hue = (sixth * 60 + 360) % 360;
    const word = HUES.find(([to]) => hue < to)?.[1] ?? 'Red';
    const light = (high + low) / 510;
    const saturation = span / (255 * (1 - Math.abs(2 * light - 1)));
    const color = t(word);
    if (saturation < 0.25) return t('{color}-Gray', { color });
    if (light < 0.3) return t('Dark {color}', { color });
    return light > 0.8 ? t('Light {color}', { color }) : color;
}

const PLACES: Readonly<Record<string, string>> = {
    Background: 'Background {n}',
    Text: 'Text {n}',
    Accent: 'Accent {n}',
};

/** The theme's colours row by row, with Word's names: "Blue, Accent 1,
 *  Lighter 80%". */
export function themePalette(swatches: readonly ThemeSwatch[]): PaletteColor[] {
    return swatches.map(({ theme, color }, i) => {
        const itself = swatches[i % PALETTE_COLUMNS]?.color ?? color;
        const place = PLACES[theme.slot.slice(0, -1)] ?? theme.slot;
        const names = [colorWord(itself), t(place, { n: theme.slot.slice(-1) })];
        const shade = theme.shade ?? 0;
        if (shade > 0) names.push(t('Lighter {n}%', { n: shade }));
        if (shade < 0) names.push(t('Darker {n}%', { n: -shade }));
        return { hex: toHex(color), name: names.join(t(', ')), theme };
    });
}

const STANDARD_COLORS = [
    { hex: '#c00000', name: 'Dark Red' },
    { hex: '#ff0000', name: 'Red' },
    { hex: '#ffc000', name: 'Orange' },
    { hex: '#ffff00', name: 'Yellow' },
    { hex: '#92d050', name: 'Light Green' },
    { hex: '#00b050', name: 'Green' },
    { hex: '#00b0f0', name: 'Light Blue' },
    { hex: '#0070c0', name: 'Blue' },
    { hex: '#002060', name: 'Dark Blue' },
    { hex: '#7030a0', name: 'Purple' },
] as const;

export const standardPalette = (): PaletteColor[] =>
    STANDARD_COLORS.map(({ hex, name }) => ({ hex, name: t(name) }));

/** Word's "Automatic" for the colour of text (issue #1070). */
export const AUTOMATIC_COLOR: Color = { r: 0, g: 0, b: 0, a: 0 };

export function toHex(c: Color): string {
    return `#${[c.r, c.g, c.b].map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

/** `#rrggbb` or `rrggbb` as an opaque colour. */
export function fromHex(hex: string): Color | undefined {
    const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
    if (!m?.[1]) return undefined;
    const v = parseInt(m[1], 16);
    return { r: (v >> 16) & 0xff, g: (v >> 8) & 0xff, b: v & 0xff, a: 255 };
}

/** Where an arrow key goes from item `at` of `count` swatches in rows of
 *  `columns`; `undefined`: not a move of the grid. `back` is the arrow that
 *  goes to the previous column (Left, or Right in a right-to-left page). */
export function gridStep(
    key: string,
    at: number,
    count: number,
    columns: number,
    rtl: boolean,
): number | undefined {
    const to = {
        [rtl ? 'ArrowLeft' : 'ArrowRight']: at + 1,
        [rtl ? 'ArrowRight' : 'ArrowLeft']: at - 1,
        ArrowDown: at + columns,
        ArrowUp: at - columns,
    }[key];
    if (to === undefined) return undefined;
    return to >= 0 && to < count ? to : undefined;
}
