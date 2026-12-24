/**
 * What the Shape Fill, Shape Outline and Text Margins tools offer (issue
 * #1304), after Word's menus. DOM-free.
 */
import type { Color, ShapeDash, ShapeInsets, ShapeLook } from '@nge/core';
import type { PaletteColor } from './pagePalette';

export const EMU_PER_PT = 12_700;

/** Word's "Weight" list, points. */
export const OUTLINE_WEIGHTS: readonly { readonly pt: number; readonly written: string }[] = [
    { pt: 0.25, written: '¼' },
    { pt: 0.5, written: '½' },
    { pt: 0.75, written: '¾' },
    { pt: 1, written: '1' },
    { pt: 1.5, written: '1½' },
    { pt: 2.25, written: '2¼' },
    { pt: 3, written: '3' },
    { pt: 4.5, written: '4½' },
    { pt: 6, written: '6' },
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

export const INSET_SIDES: readonly {
    readonly side: InsetSide;
    readonly label: string;
    readonly name: string;
}[] = [
    { side: 'left_emu', label: 'Left', name: 'Left text margin (inches)' },
    { side: 'right_emu', label: 'Right', name: 'Right text margin (inches)' },
    { side: 'top_emu', label: 'Top', name: 'Top text margin (inches)' },
    { side: 'bottom_emu', label: 'Bottom', name: 'Bottom text margin (inches)' },
];

/** The margins of a box with everything sent for it so far. A command names all
 *  four, and what the engine reads back comes a moment behind its answer: the
 *  second of two sides set one right after the other took back the first. */
export function insetAsks() {
    let last: { box: string; insets: ShapeInsets; seen?: ShapeInsets | undefined } | undefined;
    return {
        /** What to send for one side of `box`, whose margins read `now`. */
        ask(box: string, now: ShapeInsets, side: InsetSide, emu: number) {
            /* Until something else is read than when the engine answered. */
            const waits = last?.box === box && (last.seen === undefined || last.seen === now);
            const insets: ShapeInsets = { ...(waits && last ? last.insets : now), [side]: emu };
            const mine: NonNullable<typeof last> = { box, insets };
            last = mine;
            return {
                insets,
                /** The engine has answered; the margins read `seen` then,
                 *  `undefined` when it refused. */
                answered(seen: ShapeInsets | undefined) {
                    if (last !== mine) return;
                    if (seen === undefined) last = undefined;
                    else mine.seen = seen;
                },
            };
        },
    };
}
