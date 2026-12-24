/**
 * The colours of the Page Color menu (issue #860), as Word for the web shows
 * them: ten theme colours, five shades of each, and ten standard colours. The
 * theme is Office's own; a document's own theme is not read (issue #938).
 */
import type { Color } from '@nge/core';

export interface PaletteColor {
    /** `#rrggbb`, lower case. */
    hex: string;
    name: string;
}

const LIGHT = ['Lighter 80%', 'Lighter 60%', 'Lighter 40%', 'Darker 25%', 'Darker 50%'];

/** Column by column: the theme colour, then its five shades. */
const THEME: readonly (readonly [string, readonly string[], string])[] = [
    [
        'White, Background 1',
        ['Darker 5%', 'Darker 15%', 'Darker 25%', 'Darker 35%', 'Darker 50%'],
        'ffffff f2f2f2 d9d9d9 bfbfbf a6a6a6 808080',
    ],
    [
        'Black, Text 1',
        ['Lighter 50%', 'Lighter 35%', 'Lighter 25%', 'Lighter 15%', 'Lighter 5%'],
        '000000 808080 595959 404040 262626 0d0d0d',
    ],
    [
        'Gray, Background 2',
        ['Darker 10%', 'Darker 25%', 'Darker 50%', 'Darker 75%', 'Darker 90%'],
        'e7e6e6 d0cece aeaaaa 767171 3b3838 181717',
    ],
    ['Blue-Gray, Text 2', LIGHT, '44546a d5dce4 acb9ca 8496b0 323e4f 222b35'],
    ['Blue, Accent 1', LIGHT, '4472c4 d9e2f3 b4c6e7 8eaadb 2f5496 1f3864'],
    ['Orange, Accent 2', LIGHT, 'ed7d31 fbe4d5 f7caac f4b083 c45911 823b0b'],
    ['Gray, Accent 3', LIGHT, 'a5a5a5 ededed dbdbdb c9c9c9 7b7b7b 525252'],
    ['Gold, Accent 4', LIGHT, 'ffc000 fff2cc ffe599 ffd966 bf8f00 7f5f00'],
    ['Blue, Accent 5', LIGHT, '5b9bd5 deeaf6 bdd6ee 9cc2e5 2e74b5 1f4d78'],
    ['Green, Accent 6', LIGHT, '70ad47 e2efd9 c5e0b3 a8d08d 538135 375623'],
];

export const PALETTE_COLUMNS = THEME.length;

/** Row by row: the theme colours, then their shades. */
export const THEME_COLORS: readonly PaletteColor[] = Array.from({ length: 6 }, (_, row) =>
    THEME.map(([name, shades, hexes]) => ({
        hex: `#${hexes.split(' ')[row] ?? 'ffffff'}`,
        name: row === 0 ? name : `${name}, ${shades[row - 1] ?? ''}`,
    })),
).flat();

export const STANDARD_COLORS: readonly PaletteColor[] = [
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
];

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
