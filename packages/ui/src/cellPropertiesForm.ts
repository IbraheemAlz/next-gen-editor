/**
 * cellPropertiesForm — what Cell Properties holds while it is open and the ONE
 * patch its Apply sends (issues #978 / #1067), and what a pick in the Borders
 * menu sends. No DOM, so all of it is unit-tested.
 *
 * The form is filled once per opening, from what the engine says the selected
 * cells share. What stayed as it opened is not sent.
 */
import type {
    BridgeBorderStroke,
    BridgeCellBorders,
    TablePropertiesPatch,
    TablePropertiesReport,
} from '@nge/core';
import { DEFAULT_BORDER_EIGHTH_PT } from './borderPen';
import { t } from './language';
import { fromHex, toHex } from './pagePalette';

export type CellLine = Exclude<keyof BridgeCellBorders, 'between'>;
export type CellLines = { [line in CellLine]?: BridgeBorderStroke | undefined };

export const SIDES = ['top', 'right', 'bottom', 'left'] as const;
/** The two lines across a cell, down and up as one reads them from the left. */
export const DIAGONALS = ['tl2br', 'tr2bl'] as const;
const LINES: readonly CellLine[] = [...SIDES, ...DIAGONALS];

/** Word's names. */
export const LINE_NAMES: Record<CellLine, string> = {
    top: 'Top',
    right: 'Right',
    bottom: 'Bottom',
    left: 'Left',
    tl2br: 'Diagonal down',
    tr2bl: 'Diagonal up',
};
export const BORDER_NAMES: Record<CellLine, string> = {
    top: 'Top border',
    right: 'Right border',
    bottom: 'Bottom border',
    left: 'Left border',
    tl2br: 'Diagonal down border',
    tr2bl: 'Diagonal up border',
};

/** Word's line of a new border: single, 1/2 pt, automatic colour. */
const PLAIN_LINE: BridgeBorderStroke = {
    style: 'Single',
    size_eighth_pt: DEFAULT_BORDER_EIGHTH_PT,
    color: undefined,
};
/** A line that is switched off: no value at all would leave it as it is. */
export const NO_LINE: BridgeBorderStroke = { style: 'None', size_eighth_pt: 0, color: undefined };

export const isDrawn = (line: BridgeBorderStroke | undefined): line is BridgeBorderStroke =>
    line !== undefined && line.style !== 'None';

export interface CellPropertiesForm {
    /** The colour as it is typed, empty for "No Color"; `undefined`: the
     *  selected cells have different ones. */
    shading: string | undefined;
    /** Left and right are the page's. A line without a value is one the
     *  selected cells do not share. */
    borders: CellLines;
}

/** The left line in the model is the first one along the table's direction:
 *  the right one of a right-to-left table. The diagonals are the page's. */
function turned(lines: CellLines, t: TablePropertiesReport): CellLines {
    return t.bidi_visual ? { ...lines, left: lines.right, right: lines.left } : { ...lines };
}

export function openCellForm(t: TablePropertiesReport): CellPropertiesForm {
    const { fill } = t;
    return {
        shading: fill && (fill.kind === 'NONE' ? '' : toHex(fill.color)),
        borders: turned(t.borders, t),
    };
}

type CellsPatch = NonNullable<TablePropertiesPatch['cells']>;

const selected = (t: TablePropertiesReport): CellsPatch => ({
    from_row: t.from_row,
    from_col: t.from_col,
    to_row: t.to_row,
    to_col: t.to_col,
});

/** `lines` (left and right as on the page) for the selected cells. */
export function linesPatch(lines: CellLines, t: TablePropertiesReport): TablePropertiesPatch {
    const borders: CellLines = {};
    const named = turned(lines, t);
    for (const line of LINES) {
        if (named[line]) borders[line] = named[line];
    }
    return { cells: { ...selected(t), borders: borders as BridgeCellBorders } };
}

const same = (a: BridgeBorderStroke | undefined, b: BridgeBorderStroke | undefined) =>
    JSON.stringify(a) === JSON.stringify(b);

/** What Apply sends; without a `patch` there is nothing to send. */
export function cellPatch(
    opened: CellPropertiesForm,
    form: CellPropertiesForm,
    table: TablePropertiesReport,
): { patch: TablePropertiesPatch | undefined } | { error: string } {
    const cells = selected(table);
    const hex = form.shading?.trim();
    if (hex === '' && opened.shading !== '') {
        cells.fill = { kind: 'NONE' };
    } else if (hex) {
        const color = fromHex(hex);
        if (!color) {
            return { error: t('Invalid shading hex: "{hex}". Use #RRGGBB or RRGGBB.', { hex }) };
        }
        if (toHex(color) !== opened.shading) cells.fill = { kind: 'COLOR', color };
    }
    const changed: CellLines = {};
    for (const line of LINES) {
        if (!same(form.borders[line], opened.borders[line])) changed[line] = form.borders[line];
    }
    const { borders } = linesPatch(changed, table).cells ?? {};
    if (borders && Object.keys(borders).length > 0) cells.borders = borders;
    return { patch: cells.fill || cells.borders ? { cells } : undefined };
}

/** The entries of the Borders menu. */
export type LineChoice = CellLine | 'all' | 'none';

/** Is the entry on for what the selected cells show? */
export function isChosen(choice: LineChoice, t: TablePropertiesReport): boolean {
    const shown = turned(t.borders, t);
    if (choice === 'all') return SIDES.every((side) => isDrawn(shown[side]));
    if (choice === 'none') return LINES.every((line) => shown[line]?.style === 'None');
    return isDrawn(shown[choice]);
}

/** What a pick in the menu sends: "all" and "none" set, a line goes on or off. */
export function choicePatch(choice: LineChoice, t: TablePropertiesReport): TablePropertiesPatch {
    if (choice === 'all' || choice === 'none') {
        const [lines, stroke] = choice === 'all' ? [SIDES, PLAIN_LINE] : [LINES, NO_LINE];
        return linesPatch(Object.fromEntries(lines.map((line) => [line, stroke])), t);
    }
    return linesPatch({ [choice]: isChosen(choice, t) ? NO_LINE : PLAIN_LINE }, t);
}
