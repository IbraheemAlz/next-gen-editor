/**
 * What the Shape Fill, Shape Outline and Text Margins tools offer (issue
 * #1304), after Word's menus. DOM-free.
 */
import type { Color, ShapeDash, ShapeInsets, ShapeLook } from '@nge/core';
import type { PaletteColor } from './pagePalette';

export const EMU_PER_PT = 12_700;

/** Word's "Weight" list, points. */
export const OUTLINE_WEIGHTS: readonly { readonly pt: number; readonly label: string }[] = [
    { pt: 0.25, label: '¼ pt' },
    { pt: 0.5, label: '½ pt' },
    { pt: 0.75, label: '¾ pt' },
    { pt: 1, label: '1 pt' },
    { pt: 1.5, label: '1½ pt' },
    { pt: 2.25, label: '2¼ pt' },
    { pt: 3, label: '3 pt' },
    { pt: 4.5, label: '4½ pt' },
    { pt: 6, label: '6 pt' },
];

/** Word's "Dashes" list; `sample` is the pattern in line widths. */
export const OUTLINE_DASHES: readonly {
    readonly id: ShapeDash;
    readonly label: string;
    readonly sample: string;
}[] = [
    { id: 'solid', label: 'Solid', sample: '' },
    { id: 'round_dot', label: 'Round dot', sample: '0 2' },
    { id: 'square_dot', label: 'Square dot', sample: '1 1' },
    { id: 'dash', label: 'Dash', sample: '4 3' },
    { id: 'dash_dot', label: 'Dash dot', sample: '4 3 1 3' },
    { id: 'long_dash', label: 'Long dash', sample: '8 3' },
    { id: 'long_dash_dot', label: 'Long dash dot', sample: '8 3 1 3' },
    { id: 'long_dash_dot_dot', label: 'Long dash dot dot', sample: '8 3 1 3 1 3' },
];

/** The weight that is checked: a file may have one between two of the list. */
export const weightOf = (look: ShapeLook | undefined): number | undefined =>
    look?.outlined
        ? OUTLINE_WEIGHTS.find((w) => Math.abs(w.pt * EMU_PER_PT - look.outline_width_emu) < 100)
              ?.pt
        : undefined;

/** How far a file's shade of a theme colour may be off the palette's: both are
 *  worked out, and rounded, on the way through the lightness. */
const NEAR = 2;

/** The palette's own colour for `color`, so that it is the checked one. */
export function paletteHex(
    color: Color | undefined,
    palette: readonly PaletteColor[],
): string | undefined {
    if (!color) return undefined;
    const channels = [color.r, color.g, color.b];
    const hex = `#${channels.map((v) => v.toString(16).padStart(2, '0')).join('')}`;
    const off = (c: PaletteColor): number =>
        Math.max(
            ...channels.map((v, i) =>
                Math.abs(v - parseInt(c.hex.slice(1 + 2 * i, 3 + 2 * i), 16)),
            ),
        );
    let best: PaletteColor | undefined;
    for (const c of palette) if (off(c) <= NEAR && (!best || off(c) < off(best))) best = c;
    return best?.hex ?? hex;
}

export type InsetSide = keyof ShapeInsets;

export const INSET_SIDES: readonly { readonly side: InsetSide; readonly label: string }[] = [
    { side: 'left_emu', label: 'Left' },
    { side: 'right_emu', label: 'Right' },
    { side: 'top_emu', label: 'Top' },
    { side: 'bottom_emu', label: 'Bottom' },
];
