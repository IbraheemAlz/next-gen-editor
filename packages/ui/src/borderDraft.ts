/**
 * borderDraft - the rules of the paragraph border dialog without its DOM: the
 * lines the pen has, what a click on an edge does, Word's settings "None",
 * "Box" and "Shadow" (issue #1170), and which edges an Apply is about (issues
 * #657 / #824). `ParagraphBorderEditor` draws them.
 */
import { createComputed, createSignal, on, type Accessor } from 'solid-js';
import type {
    BorderEdges,
    BridgeBorderStroke,
    BridgeBorderStyle,
    BridgeCellBorders,
    Color,
    ParagraphBordersPatch,
} from '@nge/core';
import { DEFAULT_BORDER_EIGHTH_PT } from './borderPen';
import { t } from './language';

export type Side = 'top' | 'right' | 'bottom' | 'left';
/** `between`: the line between two paragraphs in one box. */
export type Edge = Side | 'between';

export const SIDES: readonly Side[] = ['top', 'right', 'bottom', 'left'];
export const PARAGRAPH_EDGES: readonly Edge[] = [...SIDES, 'between'];

export const EDGE_NAMES: Record<Edge, string> = {
    top: 'Top border',
    right: 'Right border',
    bottom: 'Bottom border',
    left: 'Left border',
    between: 'Line between paragraphs',
};

export const NO_BORDERS: BridgeCellBorders = {
    top: undefined,
    right: undefined,
    bottom: undefined,
    left: undefined,
};
export const NO_EDGES: BorderEdges = {
    top: false,
    right: false,
    bottom: false,
    left: false,
    between: false,
};
const marked = (of: BorderEdges, edges: readonly Edge[], to: boolean): BorderEdges => ({
    ...of,
    ...Object.fromEntries(edges.map((edge) => [edge, to])),
});

/** Points between the text and a line that is new, as in Word. */
const NEW_SPACE: Record<Edge, number> = { top: 1, bottom: 1, left: 4, right: 4, between: 1 };
/** What Word's boxes take. */
export const MAX_SPACE_PT = 31;

/** Word's line styles in the order of its box. A compound line is named as it
 *  is painted, from the top down and from left to right; the names of the
 *  file say it the other way round (issue #644). */
export const LINE_STYLES: readonly (readonly [BridgeBorderStyle, string])[] = [
    ['Single', 'Solid'],
    ['Dotted', 'Dotted'],
    ['DashSmallGap', 'Dashed, small gaps'],
    ['Dashed', 'Dashed, large gaps'],
    ['DotDash', 'Dash, dot'],
    ['DotDotDash', 'Dash, dot, dot'],
    ['Double', 'Double'],
    ['Triple', 'Triple'],
    ['ThinThickSmallGap', 'Thick, thin, small gap'],
    ['ThickThinSmallGap', 'Thin, thick, small gap'],
    ['ThinThickThinSmallGap', 'Thin, thick, thin, small gaps'],
    ['ThinThickMediumGap', 'Thick, thin, medium gap'],
    ['ThickThinMediumGap', 'Thin, thick, medium gap'],
    ['ThinThickThinMediumGap', 'Thin, thick, thin, medium gaps'],
    ['ThinThickLargeGap', 'Thick, thin, large gap'],
    ['ThickThinLargeGap', 'Thin, thick, large gap'],
    ['ThinThickThinLargeGap', 'Thin, thick, thin, large gaps'],
    ['Wave', 'Wave'],
    ['DoubleWave', 'Double wave'],
    ['DashDotStroked', 'Slanted stripes'],
    ['ThreeDEmboss', '3-D, raised'],
    ['ThreeDEngrave', '3-D, sunken'],
    ['Outset', 'Outset'],
    ['Inset', 'Inset'],
];
/** One line like `Single`, which only a file can ask for. */
const THICK = ['Thick', 'Thick'] as const;

/** The styles to choose from while the pen has `style`. */
export function lineStyles(style: BridgeBorderStyle): typeof LINE_STYLES {
    return style === 'Thick' ? [...LINE_STYLES, THICK] : LINE_STYLES;
}

/** A line in words. */
export function lineLabel(line: BridgeBorderStroke): string {
    if (line.style === 'Art') return t('picture border');
    const style = lineStyles(line.style).find(([id]) => id === line.style);
    return t('{style}, {n} pt', {
        style: t(style?.[1] ?? line.style).toLowerCase(),
        n: line.size_eighth_pt / 8,
    });
}

/** The pen a dialog opens with: the line the first edge has, else Word's. A
 *  picture border cannot be drawn. */
export function openingPen(borders: BridgeCellBorders): BridgeBorderStroke {
    return penLike(
        PARAGRAPH_EDGES.map((edge) => borders[edge]).find(
            (s) => s !== undefined && s.style !== 'Art',
        ),
    );
}

/** The pen that draws `line`; without one Word's. */
export function penLike(line: BridgeBorderStroke | undefined): BridgeBorderStroke {
    return {
        style: line?.style ?? 'Single',
        size_eighth_pt: line?.size_eighth_pt ?? DEFAULT_BORDER_EIGHTH_PT,
        color: line?.color,
    };
}

const sameColor = (a: Color | undefined, b: Color | undefined): boolean =>
    a === b || (!!a && !!b && a.r === b.r && a.g === b.g && a.b === b.b && a.a === b.a);

const sameLine = (a: BridgeBorderStroke, b: BridgeBorderStroke): boolean =>
    a.style === b.style && a.size_eighth_pt === b.size_eighth_pt && sameColor(a.color, b.color);

/** The pen's line on an edge of a paragraph that has the line `now`: at the
 *  distance the edge has, a new one at Word's. Without a distance each of the
 *  selected paragraphs keeps its own: they have several, or (`mixed`) other
 *  lines there. */
export function paragraphLine(
    pen: BridgeBorderStroke,
    edge: Edge,
    now: BridgeBorderStroke | undefined,
    mixed: boolean,
): BridgeBorderStroke {
    if (mixed) return pen;
    if (now && now.space_pt === undefined) return pen;
    return { ...pen, space_pt: now?.space_pt ?? NEW_SPACE[edge] };
}

/** The settings a click makes; Word's "3-D" is only kept. */
export const BORDER_SETTINGS = [
    ['none', 'None'],
    ['box', 'Box'],
    ['shadow', 'Shadow'],
] as const;
export type BorderSetting = (typeof BORDER_SETTINGS)[number][0];

/** The setting these borders are; `undefined` for some of the sides alone, a
 *  3-D box, and paragraphs that differ. */
export function borderSetting(
    borders: BridgeCellBorders,
    mixed: BorderEdges,
): BorderSetting | undefined {
    if (PARAGRAPH_EDGES.some((edge) => mixed[edge])) return undefined;
    const sides = SIDES.map((side) => borders[side]);
    if (!borders.between && sides.every((line) => line === undefined)) return 'none';
    if (sides.every((line) => line?.shadow === false)) return 'box';
    return sides.every((line) => line?.shadow === true) ? 'shadow' : undefined;
}

/** Has a line drawn on `edge` a shadow? As the line there, else when all the
 *  other sides have one; `undefined` leaves each of the selected paragraphs its
 *  own. */
export function shadowOn(
    borders: BridgeCellBorders,
    edge: Edge,
    mixed: boolean,
): boolean | undefined {
    if (mixed || edge === 'between') return undefined;
    const now = borders[edge];
    if (now) return now.shadow;
    const others = SIDES.flatMap((side) => borders[side] ?? []);
    return others.length > 0 && others.every((line) => line.shadow === true);
}

/** What a click makes of an edge, as in Word: `line`, or nothing where it has
 *  that one already. */
export function clicked(
    now: BridgeBorderStroke | undefined,
    line: BridgeBorderStroke,
    mixed: boolean,
): BridgeBorderStroke | undefined {
    return now && !mixed && sameLine(now, line) ? undefined : line;
}

export function withEdges(
    borders: BridgeCellBorders,
    edges: readonly Edge[],
    line: (edge: Edge) => BridgeBorderStroke | undefined,
): BridgeCellBorders {
    const { between, ...sides } = borders;
    let rule = between;
    for (const edge of edges) {
        if (edge === 'between') rule = line(edge);
        else sides[edge] = line(edge);
    }
    return rule ? { ...sides, between: rule } : sides;
}

const sameEdge = (
    a: BridgeBorderStroke | undefined,
    b: BridgeBorderStroke | undefined,
): boolean =>
    a === b ||
    (!!a && !!b && sameLine(a, b) && a.space_pt === b.space_pt && a.shadow === b.shadow);

/** What OK says of the lines of one style (issue #1375), which were `was` and
 *  are `now`: the edges that look otherwise, and nothing about the others.
 *  `undefined`: there are none. */
export function bordersChange(
    was: BridgeCellBorders,
    now: BridgeCellBorders,
): ParagraphBordersPatch | undefined {
    const changed = PARAGRAPH_EDGES.filter((edge) => !sameEdge(was[edge], now[edge]));
    if (changed.length === 0) return undefined;
    return {
        lines: withEdges(NO_BORDERS, changed, (edge) => now[edge]),
        edges: marked(NO_EDGES, changed, true),
    };
}

export interface BorderDraft {
    borders: Accessor<BridgeCellBorders>;
    /** The edges where the selected paragraphs have other lines, until one is
     *  set. */
    mixed: Accessor<BorderEdges>;
    change(next: BridgeCellBorders, edges: readonly Edge[]): void;
    /** What Apply sends: the edges the user set and nothing about the others.
     *  `undefined`: there are none. */
    edit(): { borders: BridgeCellBorders; edges: BorderEdges } | undefined;
}

/** What the dialog over paragraphs holds, filled once per opening from what
 *  the engine shows (`shown`, `apart`): its replies come while it is open. */
export function createBorderDraft(
    open: Accessor<boolean>,
    shown: Accessor<BridgeCellBorders | undefined>,
    apart: Accessor<BorderEdges | undefined>,
): BorderDraft {
    const [borders, setBorders] = createSignal(NO_BORDERS);
    const [mixed, setMixed] = createSignal(NO_EDGES);
    let touched = NO_EDGES;
    createComputed(
        on(open, (isOpen) => {
            if (!isOpen) return;
            setBorders(shown() ?? NO_BORDERS);
            setMixed(apart() ?? NO_EDGES);
            touched = NO_EDGES;
        }),
    );
    return {
        borders,
        mixed,
        change(next, edges) {
            touched = marked(touched, edges, true);
            setMixed((m) => marked(m, edges, false));
            setBorders(next);
        },
        edit: () =>
            PARAGRAPH_EDGES.some((edge) => touched[edge])
                ? { borders: borders(), edges: touched }
                : undefined,
    };
}
