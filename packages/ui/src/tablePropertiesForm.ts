/**
 * tablePropertiesForm — issue #864: the Table Properties dialog as data.
 *
 * The dialog opens with what the selection has in common; a value the
 * selected rows / columns / cells do not share opens EMPTY, and a field left
 * as it opened sends nothing (so OK after a look changes nothing, and
 * editing one row's height never touches another's header flag). Everything
 * OK does change goes in ONE patch: one command, one undo step.
 */
import type {
    CellMarginSides,
    CellVerticalAlignment,
    TableAlignment,
    TableCellsPatch,
    TablePropertiesPatch,
    TablePropertiesReport,
    TableRowHeight,
    TableWidth,
} from '@nge/core';
import { t } from './language';
import { toWesternDigits, typedDecimal } from './typedNumber';

/** `''` = the selection is mixed. */
export type Mixed<T extends string> = T | '';
export type WidthKind = 'AUTO' | 'POINTS' | 'PERCENT';
export type HeightKind = 'AUTO' | 'AT_LEAST' | 'EXACTLY';
/** A side of a cell in the table's reading direction. */
export type CellSide = keyof CellMarginSides;
/** Cell margins as they are typed. */
export type Margins = Record<CellSide, string>;

export interface TablePropertiesForm {
    alignment: TableAlignment;
    indent: string;
    widthKind: WidthKind;
    width: string;
    heightKind: Mixed<HeightKind>;
    height: string;
    allowBreak: Mixed<'yes' | 'no'>;
    header: Mixed<'yes' | 'no'>;
    columnKind: Mixed<WidthKind>;
    column: string;
    vertical: Mixed<CellVerticalAlignment>;
    /** Issue #919 - the table's margins for its cells. */
    margins: Margins;
    /** "Same as the whole table": the cells have none of their own. */
    sameMargins: Mixed<'yes' | 'no'>;
    cellMargins: Margins;
}

type NamedSide = readonly [CellSide, 'Top' | 'Left' | 'Bottom' | 'Right'];
const namedSides = (left: CellSide, right: CellSide): readonly NamedSide[] => [
    ['top', 'Top'],
    [left, 'Left'],
    ['bottom', 'Bottom'],
    [right, 'Right'],
];
const LTR_SIDES = namedSides('start', 'end');
const RTL_SIDES = namedSides('end', 'start');

/** The sides in the order the boxes stand (two a line), by the names they
 *  have on the page. The same list every time: `<For>` builds a box anew for
 *  a new entry, and the one being typed in would lose the focus. */
export const marginSides = (rtl: boolean): readonly NamedSide[] => (rtl ? RTL_SIDES : LTR_SIDES);

/** A measure as the dialog shows it: at most two decimals. */
export function formatMeasure(value: number | undefined): string {
    return value === undefined ? '' : String(Math.round(value * 100) / 100);
}

function widthOf(w: TableWidth | undefined): string {
    if (w?.kind === 'POINTS') return formatMeasure(w.points);
    return w?.kind === 'PERCENT' ? formatMeasure(w.percent) : '';
}

const marginsOf = (m: CellMarginSides = {}): Margins => ({
    top: formatMeasure(m.top),
    start: formatMeasure(m.start),
    bottom: formatMeasure(m.bottom),
    end: formatMeasure(m.end),
});

const flag = (v: boolean | undefined): Mixed<'yes' | 'no'> =>
    v === undefined ? '' : v ? 'yes' : 'no';

export function openForm(t: TablePropertiesReport): TablePropertiesForm {
    const height = t.row_height;
    return {
        alignment: t.alignment,
        indent: formatMeasure(t.indent_pt),
        widthKind: t.width.kind,
        width: widthOf(t.width),
        heightKind: height?.kind ?? '',
        height: height && height.kind !== 'AUTO' ? formatMeasure(height.points) : '',
        allowBreak: flag(t.allow_break),
        header: flag(t.header),
        columnKind: t.column_width?.kind ?? '',
        column: widthOf(t.column_width),
        vertical: t.vertical ?? '',
        margins: marginsOf(t.default_margins),
        sameMargins: flag(t.own_margins === undefined ? undefined : !t.own_margins),
        cellMargins: marginsOf(t.margins),
    };
}

/** The table's margin on one side; the cells that go by the table show it. */
export function withTableMargin(
    f: TablePropertiesForm,
    side: CellSide,
    typed: string,
): Pick<TablePropertiesForm, 'margins' | 'cellMargins'> {
    const margins = { ...f.margins, [side]: typed };
    return { margins, cellMargins: f.sameMargins === 'yes' ? margins : f.cellMargins };
}

/** "Same as the whole table" on or off; off starts from what the cells show. */
export const withSameMargins = (
    f: TablePropertiesForm,
    same: 'yes' | 'no',
): Pick<TablePropertiesForm, 'sameMargins' | 'cellMargins'> => ({
    sameMargins: same,
    cellMargins: same === 'yes' ? f.margins : f.cellMargins,
});

/** Whether the header flag of the selected rows does anything: a row repeats
 *  only when every row above it does. Lower down the flag was saved and
 *  nothing repeated, in Word neither. */
export function canRepeat(t: TablePropertiesReport): boolean {
    return t.from_row <= t.header_rows;
}

/** What a measure starts from when the user picks its kind: the size on the
 *  page, or the whole for a percentage. */
export function suggestedMeasure(kind: string, shownPt: number | undefined): string {
    if (kind === 'AUTO' || kind === '') return '';
    return kind === 'PERCENT' ? '100' : formatMeasure(shownPt);
}

const MAX_PT = 1584;
const MAX_PERCENT = 600;

/** Points per unit a measure may be typed in, as in Word's boxes. */
const UNITS: Record<string, number> = { pt: 1, in: 72, '"': 72, cm: 72 / 2.54, mm: 72 / 25.4 };

/** What a message calls the box it is about. */
const BOX = {
    rowHeight: 'Row height',
    indent: 'Indent from start',
    tableWidth: 'Preferred width',
    columnWidth: 'Column width',
    margins: 'Default cell margin',
    cellMargins: 'Cell margin',
} as const;

/** The number in `raw`, or why it is none. A measure in points also takes
 *  "2 cm", "20 mm", "1 in"; a percentage its sign. */
function measure(
    raw: string,
    label: string,
    max: number,
    unit: 'pt' | 'percent',
    min = 0,
): number | { error: string } {
    const [, digits = '', suffix = ''] =
        toWesternDigits(raw.trim()).match(/^(-?[\d.,\u066B]+)\s*(\D*)$/) ?? [];
    const factor =
        suffix === '' ? 1 : unit === 'pt' ? UNITS[suffix.toLowerCase()] : suffix === '%' ? 1 : undefined;
    const value = typedDecimal(digits) * (factor ?? NaN);
    return !Number.isFinite(value) || value < min || value > max
        ? {
              error: t(
                  unit === 'pt'
                      ? '{what}: type a number from {min} to {max} pt.'
                      : '{what}: type a number from {min} to {max} percent.',
                  { what: t(label), min, max },
              ),
          }
        : value;
}

function widthFrom(kind: WidthKind, raw: string, label: string): TableWidth | { error: string } {
    if (kind === 'AUTO') return { kind };
    const percent = kind === 'PERCENT';
    const value = measure(raw, label, percent ? MAX_PERCENT : MAX_PT, percent ? 'percent' : 'pt');
    if (typeof value !== 'number') return value;
    return percent ? { kind: 'PERCENT', percent: value } : { kind: 'POINTS', points: value };
}

function heightFrom(kind: HeightKind, raw: string): TableRowHeight | { error: string } {
    if (kind === 'AUTO') return { kind };
    const value = measure(raw, BOX.rowHeight, MAX_PT, 'pt');
    return typeof value === 'number' ? { kind, points: value } : value;
}

/** The sides whose number changed, or every one that has a number. */
function marginsFrom(
    opened: Margins,
    now: Margins,
    label: string,
    rtl: boolean,
    every = false,
): { sides: CellMarginSides } | { error: string } {
    const sides: CellMarginSides = {};
    for (const [side, name] of marginSides(rtl)) {
        if (now[side] === opened[side] && !(every && now[side] !== '')) continue;
        const which = [t(label), t(name.toLowerCase())].join(t(', '));
        const value = measure(now[side], which, MAX_PT, 'pt');
        if (typeof value !== 'number') return value;
        sides[side] = value;
    }
    return { sides };
}

const some = (sides: CellMarginSides) => Object.keys(sides).length > 0;

/** What OK sends: only what differs from `opened`; `undefined` when nothing
 *  does. */
export function patchFrom(
    opened: TablePropertiesForm,
    form: TablePropertiesForm,
    t: TablePropertiesReport,
): { patch: TablePropertiesPatch | undefined } | { error: string } {
    const patch: TablePropertiesPatch = {};
    const changed = (...keys: (keyof TablePropertiesForm)[]) =>
        keys.some((k) => form[k] !== opened[k]);

    if (changed('alignment')) patch.alignment = form.alignment;
    if (changed('indent')) {
        const indent = measure(form.indent, BOX.indent, MAX_PT, 'pt', -MAX_PT);
        if (typeof indent !== 'number') return indent;
        patch.indent_pt = indent;
    }
    if (changed('widthKind', 'width')) {
        const width = widthFrom(form.widthKind, form.width, BOX.tableWidth);
        if ('error' in width) return width;
        patch.width = width;
    }
    const rows: NonNullable<TablePropertiesPatch['rows']> = { from: t.from_row, to: t.to_row };
    if (changed('heightKind', 'height') && form.heightKind !== '') {
        const height = heightFrom(form.heightKind, form.height);
        if ('error' in height) return height;
        rows.height = height;
    }
    if (changed('allowBreak') && form.allowBreak !== '') rows.allow_break = form.allowBreak === 'yes';
    if (changed('header') && form.header !== '') rows.header = form.header === 'yes';
    if (Object.keys(rows).length > 2) patch.rows = rows;
    if (changed('columnKind', 'column') && form.columnKind !== '') {
        const width = widthFrom(form.columnKind, form.column, BOX.columnWidth);
        if ('error' in width) return width;
        patch.columns = { from: t.from_col, to: t.to_col, width };
    }
    const table = marginsFrom(opened.margins, form.margins, BOX.margins, t.bidi_visual);
    if ('error' in table) return table;
    if (some(table.sides)) patch.cell_margins = table.sides;
    const cells: TableCellsPatch = {
        from_row: t.from_row,
        from_col: t.from_col,
        to_row: t.to_row,
        to_col: t.to_col,
    };
    if (changed('vertical') && form.vertical !== '') cells.vertical = form.vertical;
    if (form.sameMargins !== 'yes') {
        /* Margins of their own from now on are all four, as Word writes
           them: the table's may change later. */
        const every = changed('sameMargins');
        const own = marginsFrom(
            opened.cellMargins,
            form.cellMargins,
            BOX.cellMargins,
            t.bidi_visual,
            every,
        );
        if ('error' in own) return own;
        if (some(own.sides)) cells.margins = { kind: 'OWN', margins: own.sides };
    } else if (changed('sameMargins')) {
        cells.margins = { kind: 'TABLE' };
    }
    if (Object.keys(cells).length > 4) patch.cells = cells;
    return { patch: Object.keys(patch).length > 0 ? patch : undefined };
}
