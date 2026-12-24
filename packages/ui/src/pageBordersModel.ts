/**
 * pageBordersModel — what Word's Layout > Page Borders menu offers and what
 * it shows checked (issue #865). Pure and DOM-free: the menu renders it, the
 * engine owns the borders.
 */
import type {
    BorderColor,
    BridgeBorderStyle,
    BridgeSectionGeometry,
    Color,
    PageBorderPages,
    PageBorderSides,
} from '@nge/core';

export type PageSide = keyof PageBorderSides;

export interface Choice<T> {
    readonly id: T;
    readonly label: string;
}

/** One button per side, in Word's order. The sides are the PAGE's: `Left` is
 *  the left one in a right-to-left document too. */
export const PAGE_SIDES: readonly Choice<PageSide>[] = [
    { id: 'bottom', label: 'Bottom border' },
    { id: 'top', label: 'Top border' },
    { id: 'left', label: 'Left border' },
    { id: 'right', label: 'Right border' },
];

export const BOX: PageBorderSides = { top: true, left: true, bottom: true, right: true };
export const NO_SIDES: PageBorderSides = { top: false, left: false, bottom: false, right: false };

export const isBox = (s: PageBorderSides): boolean => s.top && s.left && s.bottom && s.right;

/** Word's weights, in eighths of a point (`w:sz`). */
export const BORDER_WEIGHTS: readonly Choice<number>[] = [
    0.25, 0.5, 0.75, 1, 1.5, 2.25, 3, 4.5, 6,
].map((pt) => ({ id: pt * 8, label: `${pt} pt` }));

export const BORDER_STYLES: readonly Choice<Exclude<BridgeBorderStyle, 'None'>>[] = [
    { id: 'Single', label: 'Solid' },
    { id: 'Dashed', label: 'Dashed' },
    { id: 'Dotted', label: 'Dotted' },
    { id: 'Double', label: 'Double' },
];

/** The colour a line has when none was chosen. */
export const AUTOMATIC = 'automatic';

/** Black to white, then Word's row of standard colours. */
export const BORDER_COLORS: readonly Choice<string>[] = [
    { id: '#000000', label: 'Black' },
    { id: '#404040', label: 'Dark gray' },
    { id: '#7f7f7f', label: 'Gray' },
    { id: '#bfbfbf', label: 'Light gray' },
    { id: '#ffffff', label: 'White' },
    { id: '#c00000', label: 'Dark red' },
    { id: '#ff0000', label: 'Red' },
    { id: '#ffc000', label: 'Orange' },
    { id: '#ffff00', label: 'Yellow' },
    { id: '#92d050', label: 'Light green' },
    { id: '#00b050', label: 'Green' },
    { id: '#00b0f0', label: 'Light blue' },
    { id: '#0070c0', label: 'Blue' },
    { id: '#002060', label: 'Dark blue' },
    { id: '#7030a0', label: 'Purple' },
];

/** "Apply to". A document of one section has no use for the last. */
export function pageChoices(sections: number): readonly Choice<PageBorderPages>[] {
    const word: Choice<PageBorderPages>[] = [
        { id: 'WholeDocument', label: 'Whole document' },
        { id: 'FirstPage', label: 'Only first page' },
        { id: 'AllExceptFirstPage', label: 'All except first page' },
    ];
    return sections > 1 ? [...word, { id: 'ThisSection', label: 'This section' }] : word;
}

const hex = (c: Color): string =>
    `#${[c.r, c.g, c.b].map((v) => v.toString(16).padStart(2, '0')).join('')}`;

/** A colour of the menu as the command takes it. */
export function borderColor(id: string): BorderColor {
    if (id === AUTOMATIC) return 'Automatic';
    const v = Number.parseInt(id.slice(1), 16);
    return { Rgb: { r: (v >> 16) & 0xff, g: (v >> 8) & 0xff, b: v & 0xff, a: 255 } };
}

/** What the menu shows. Selected sections with different borders (issue
 *  #998) show none of them, and a side chosen then is the only one. */
export interface PageBorderView {
    sides: PageBorderSides;
    /** Is there a line at all? */
    any: boolean;
    /** What all the lines have, `undefined` when they differ; without a line,
     *  what a new one gets (Word's 1 pt, solid, automatic). */
    weight: number | undefined;
    style: BridgeBorderStyle | undefined;
    color: string | undefined;
    /** Every line has one (issue #1170). */
    shadow: boolean;
    pages: PageBorderPages;
}

export function pageBorderView(
    g: Pick<BridgeSectionGeometry, 'page_borders' | 'page_border_pages' | 'mixed'>,
): PageBorderView {
    if (g.mixed?.includes('PageBorders')) {
        return {
            sides: NO_SIDES,
            any: true,
            weight: undefined,
            style: undefined,
            color: undefined,
            shadow: false,
            pages: g.page_border_pages ?? 'ThisSection',
        };
    }
    const { top, left, bottom, right } = g.page_borders ?? {};
    const lines = [top, left, bottom, right].filter((s) => s !== undefined);
    const shared = <T>(of: (s: (typeof lines)[number]) => T, fresh: T): T | undefined => {
        const [first, ...rest] = lines.map(of);
        if (first === undefined) return fresh;
        return rest.every((v) => v === first) ? first : undefined;
    };
    return {
        sides: {
            top: top !== undefined,
            left: left !== undefined,
            bottom: bottom !== undefined,
            right: right !== undefined,
        },
        any: lines.length > 0,
        weight: shared((s) => s.size_eighth_pt, 8),
        style: shared<BridgeBorderStyle>((s) => s.style, 'Single'),
        color: shared((s) => (s.color === undefined ? AUTOMATIC : hex(s.color)), AUTOMATIC),
        shadow: lines.length > 0 && lines.every((s) => s.shadow === true),
        pages: g.page_border_pages ?? 'WholeDocument',
    };
}
