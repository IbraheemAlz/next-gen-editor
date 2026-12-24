/**
 * columnsModel — the arithmetic behind the Columns menu and dialog (issue
 * #705), DOM-free. Lengths are points.
 *
 * The columns and the spaces between them ALWAYS add up to the width of the
 * section's text area, so an edit of one of them moves others. The rules are
 * the ones Word for the web's dialog follows, observed live on 2026-12-24
 * (Letter page, 6.5 in of text; `columnsModel.test.ts` replays the observed
 * sequences):
 *
 * - "Equal column width" on: only the first row is edited. A width gives the
 *   rest to the spaces, a space the rest to the widths.
 * - Off, a column's width: the columns AFTER it pay for a growth or take what
 *   a cut frees, then the spaces, then the columns before it. The last
 *   column has none after it: the spaces come first.
 * - Off, a space: the columns after it, then the other spaces, then the
 *   columns before it (the last two steps are not observed: they need every
 *   column after it at the minimum).
 * - Room freed is shared in proportion to what the takers have (equally when
 *   they have nothing); room needed is taken in equal amounts, down to the
 *   minimum: 0.5 in for a column, 0 for a space.
 * - The number of columns, equal: the space stays until the columns would
 *   drop below the minimum, then it gives way. Off: a new column copies the
 *   last one and the space before it, and everything is scaled to fit.
 * - Ticking "Equal column width" takes the first space for all of them;
 *   unticking changes no number. A preset puts the space back to 0.5 in.
 */
import type { BridgeSectionGeometry, ColumnOptions } from '@nge/core';

/** Word's narrowest column, 0.5 in. */
export const MIN_COLUMN_PT = 36;
/** Word's largest number of columns (`engine::MAX_COLUMNS`). */
export const MAX_COLUMNS = 45;
/** Word's space between columns, 0.5 in. */
export const DEFAULT_COLUMN_SPACE_PT = 36;

/** What the dialog edits. `widths` / `spaces` are in READING order: the
 *  first column of a right-to-left section is its rightmost. */
export interface ColumnsDraft {
    /** The text area the columns and spaces fill. */
    readonly textWidth: number;
    /** "Equal column width" (always on for one column). */
    readonly equal: boolean;
    readonly widths: readonly number[];
    /** The space after each column but the last. */
    readonly spaces: readonly number[];
    /** The space equal columns ask for (`<w:cols w:space>`): kept while a
     *  high count squeezes it, and while there is one column and so none to
     *  show. */
    readonly gutter: number;
    /** "Line between". */
    readonly separator: boolean;
}

/** The section's columns as they are laid out. */
export function sectionColumns(
    geometry: Pick<
        BridgeSectionGeometry,
        | 'text_width_pt'
        | 'cols'
        | 'column_gutter_pt'
        | 'equal_column_width'
        | 'column_separator'
    >,
): ColumnsDraft {
    const cols = geometry.cols ?? [];
    const textWidth = geometry.text_width_pt ?? 0;
    return {
        textWidth,
        equal: geometry.equal_column_width === true || cols.length < 2,
        widths: cols.length === 0 ? [textWidth] : cols.map((c) => c.width_pt),
        spaces: cols.slice(0, -1).map((c) => c.space_pt),
        gutter: geometry.column_gutter_pt,
        separator: geometry.column_separator === true,
    };
}

/** The most columns of at least 0.5 in a text area holds. */
export function maxColumns(textWidth: number): number {
    return Math.min(MAX_COLUMNS, Math.max(1, Math.floor(textWidth / MIN_COLUMN_PT + 1e-6)));
}

export interface Limits {
    min: number;
    max: number;
}

/** What the width of any one column may be. */
export function widthLimits(d: ColumnsDraft): Limits {
    const n = d.widths.length;
    const max = d.equal ? d.textWidth / n : d.textWidth - (n - 1) * MIN_COLUMN_PT;
    return { min: MIN_COLUMN_PT, max: Math.max(MIN_COLUMN_PT, max) };
}

/** What any one space between columns may be. */
export function spaceLimits(d: ColumnsDraft): Limits {
    const n = d.widths.length;
    const room = Math.max(0, d.textWidth - n * MIN_COLUMN_PT);
    return { min: 0, max: d.equal && n > 1 ? room / (n - 1) : room };
}

/** Values that pay for an edit together, and the least each may become. */
interface Payers {
    values: number[];
    indices: number[];
    floor: number;
}

/** Lengths closer than this are the same one: rounding residue must not
 *  look like a space that is there. */
const EPSILON_PT = 1e-6;

/** Move `need` points out of `groups` (into them when negative), in order. */
function settle(need: number, groups: Payers[]): void {
    let left = need;
    for (const { values, indices, floor } of groups) {
        if (indices.length === 0) continue;
        if (left < 0) {
            /* Room to share: in proportion to what they have. */
            const have = indices.reduce((sum, i) => sum + (values[i] ?? 0), 0);
            for (const i of indices) {
                const v = values[i] ?? 0;
                values[i] = v - left * (have > EPSILON_PT ? v / have : 1 / indices.length);
            }
            return;
        }
        /* Room to find: equal amounts, whoever reaches the floor drops out. */
        let payers = indices.filter((i) => (values[i] ?? 0) > floor);
        while (left > EPSILON_PT && payers.length > 0) {
            const share = left / payers.length;
            for (const i of payers) {
                const v = values[i] ?? 0;
                const rest = v - share;
                values[i] = rest > floor + EPSILON_PT ? rest : floor;
                left -= v - (values[i] ?? 0);
            }
            payers = payers.filter((i) => (values[i] ?? 0) > floor);
        }
        if (left <= EPSILON_PT) return;
    }
}

const range = (from: number, to: number): number[] =>
    Array.from({ length: Math.max(0, to - from) }, (_, k) => from + k);

/** `count` equal columns, `space` apart unless that leaves them under the
 *  minimum. */
function equalColumns(
    textWidth: number,
    count: number,
    space: number,
): Pick<ColumnsDraft, 'equal' | 'widths' | 'spaces'> {
    if (count < 2) return { equal: true, widths: [textWidth], spaces: [] };
    const most = Math.max(0, (textWidth - count * MIN_COLUMN_PT) / (count - 1));
    const gap = Math.min(space, most);
    const width = (textWidth - gap * (count - 1)) / count;
    return {
        equal: true,
        widths: range(0, count).map(() => width),
        spaces: range(1, count).map(() => gap),
    };
}

/** "Number of columns". */
export function setCount(d: ColumnsDraft, count: number): ColumnsDraft {
    const n = d.widths.length;
    if (count === n) return d;
    if (d.equal || count < 2) {
        return { ...d, ...equalColumns(d.textWidth, count, d.gutter) };
    }
    const widths = d.widths.slice(0, count);
    const spaces = d.spaces.slice(0, count - 1);
    while (widths.length < count) {
        spaces.push(d.spaces[n - 2] ?? d.gutter);
        widths.push(d.widths[n - 1] ?? MIN_COLUMN_PT);
    }
    const total = [...widths, ...spaces].reduce((a, b) => a + b, 0);
    const scale = d.textWidth / total;
    for (const list of [widths, spaces]) list.forEach((v, i) => (list[i] = v * scale));
    /* A column the scale left under the minimum is lifted to it at the
       others' cost (not observed in Word). */
    let short = 0;
    widths.forEach((v, i) => {
        if (v >= MIN_COLUMN_PT) return;
        short += MIN_COLUMN_PT - v;
        widths[i] = MIN_COLUMN_PT;
    });
    settle(short, [
        { values: widths, indices: range(0, count), floor: MIN_COLUMN_PT },
        { values: spaces, indices: range(0, count - 1), floor: 0 },
    ]);
    return { ...d, widths, spaces };
}

/** The width of column `index`; `width` is inside {@link widthLimits}. */
export function setWidth(d: ColumnsDraft, index: number, width: number): ColumnsDraft {
    const n = d.widths.length;
    if (n < 2) return d;
    if (d.equal) {
        const gutter = Math.max(0, (d.textWidth - n * width) / (n - 1));
        return { ...d, ...equalColumns(d.textWidth, n, gutter), gutter };
    }
    const widths = [...d.widths];
    const spaces = [...d.spaces];
    const need = width - (widths[index] ?? 0);
    widths[index] = width;
    const column = (indices: number[]): Payers => ({
        values: widths,
        indices,
        floor: MIN_COLUMN_PT,
    });
    settle(need, [
        column(range(index + 1, n)),
        { values: spaces, indices: range(0, n - 1), floor: 0 },
        column(range(0, index)),
    ]);
    return { ...d, widths, spaces };
}

/** The space after column `index`; `space` is inside {@link spaceLimits}. */
export function setSpace(d: ColumnsDraft, index: number, space: number): ColumnsDraft {
    const n = d.widths.length;
    if (index >= n - 1) return d;
    if (d.equal) {
        return { ...d, ...equalColumns(d.textWidth, n, space), gutter: space };
    }
    const widths = [...d.widths];
    const spaces = [...d.spaces];
    const need = space - (spaces[index] ?? 0);
    spaces[index] = space;
    settle(need, [
        { values: widths, indices: range(index + 1, n), floor: MIN_COLUMN_PT },
        { values: spaces, indices: range(0, n - 1).filter((i) => i !== index), floor: 0 },
        { values: widths, indices: range(0, index + 1), floor: MIN_COLUMN_PT },
    ]);
    return { ...d, widths, spaces };
}

/** "Equal column width". One column has no other width to have. */
export function setEqual(d: ColumnsDraft, equal: boolean): ColumnsDraft {
    if (equal === d.equal || d.widths.length < 2) return d;
    if (!equal) return { ...d, equal };
    const gutter = d.spaces[0] ?? d.gutter;
    return { ...d, ...equalColumns(d.textWidth, d.widths.length, gutter), gutter };
}

export function setSeparator(d: ColumnsDraft, separator: boolean): ColumnsDraft {
    return { ...d, separator };
}

export type ColumnPreset = 'one' | 'two' | 'three' | 'left' | 'right';

export const COLUMN_PRESETS: readonly {
    id: ColumnPreset;
    label: string;
    /** The columns it lays out. */
    count: number;
}[] = [
    { id: 'one', label: 'One', count: 1 },
    { id: 'two', label: 'Two', count: 2 },
    { id: 'three', label: 'Three', count: 3 },
    { id: 'left', label: 'Left', count: 2 },
    { id: 'right', label: 'Right', count: 2 },
];

/** Left / Right name the side the narrow column is on, on the PAGE: in a
 *  right-to-left section, whose first column is the rightmost, Left is the
 *  narrow column second. */
export function applyPreset(
    d: ColumnsDraft,
    preset: ColumnPreset,
    options: { rtl?: boolean; space?: number } = {},
): ColumnsDraft {
    const gutter = options.space ?? DEFAULT_COLUMN_SPACE_PT;
    if (preset === 'one' || preset === 'two' || preset === 'three') {
        const count = { one: 1, two: 2, three: 3 }[preset];
        return { ...d, ...equalColumns(d.textWidth, count, gutter), gutter };
    }
    /* Word's Left: a third of the text area less two spaces, a space, the
       rest (1.83 + 0.5 + 4.17 in of 6.5). */
    const space = Math.max(0, Math.min(gutter, d.textWidth - 2 * MIN_COLUMN_PT));
    const narrow = Math.max(MIN_COLUMN_PT, (d.textWidth - 2 * space) / 3);
    const wide = d.textWidth - space - narrow;
    const narrowFirst = (preset === 'left') !== (options.rtl === true);
    return {
        ...d,
        equal: false,
        widths: narrowFirst ? [narrow, wide] : [wide, narrow],
        spaces: [space],
        gutter,
    };
}

/** Is there room for the preset's columns? */
export function presetFits(textWidth: number, count: number): boolean {
    return count <= maxColumns(textWidth);
}

/** The preset the columns are, whatever the space between equal ones. */
export function presetOf(d: ColumnsDraft, rtl: boolean): ColumnPreset | undefined {
    const n = d.widths.length;
    if (d.equal) return n === 1 ? 'one' : n === 2 ? 'two' : n === 3 ? 'three' : undefined;
    if (n !== 2) return undefined;
    /* The file stores twentieths of a point. */
    const near = (a: number | undefined, b: number | undefined) =>
        a !== undefined && b !== undefined && Math.abs(a - b) < 0.5;
    return (['left', 'right'] as const).find((side) => {
        const p = applyPreset(d, side, { rtl });
        return near(p.widths[0], d.widths[0]) && near(p.widths[1], d.widths[1]);
    });
}

/** The `setColumns` arguments that make the section look like the draft. */
export function columnsCommand(d: ColumnsDraft): {
    count: number;
    gutterPt: number;
    options: ColumnOptions;
} {
    const count = d.widths.length;
    const options: ColumnOptions = { separator: d.separator };
    if (!d.equal) {
        options.cols = d.widths.map((width_pt, i) => ({ width_pt, space_pt: d.spaces[i] ?? 0 }));
    }
    return { count, gutterPt: d.equal ? (d.spaces[0] ?? d.gutter) : d.gutter, options };
}
