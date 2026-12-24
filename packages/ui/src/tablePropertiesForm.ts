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
    CellVerticalAlignment,
    TableAlignment,
    TablePropertiesPatch,
    TablePropertiesReport,
    TableRowHeight,
    TableWidth,
} from '@nge/core';
import { toWesternDigits, typedDecimal } from './typedNumber';

/** `''` = the selection is mixed. */
export type Mixed<T extends string> = T | '';
export type WidthKind = 'AUTO' | 'POINTS' | 'PERCENT';
export type HeightKind = 'AUTO' | 'AT_LEAST' | 'EXACTLY';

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
}

/** A measure as the dialog shows it: at most two decimals. */
export function formatMeasure(value: number | undefined): string {
    return value === undefined ? '' : String(Math.round(value * 100) / 100);
}

function widthOf(w: TableWidth | undefined): string {
    if (w?.kind === 'POINTS') return formatMeasure(w.points);
    return w?.kind === 'PERCENT' ? formatMeasure(w.percent) : '';
}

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
    };
}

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
        ? { error: `${label}: type a number from ${min} to ${max} ${unit}.` }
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
    const value = measure(raw, 'Row height', MAX_PT, 'pt');
    return typeof value === 'number' ? { kind, points: value } : value;
}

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
        const indent = measure(form.indent, 'Indent from start', MAX_PT, 'pt', -MAX_PT);
        if (typeof indent !== 'number') return indent;
        patch.indent_pt = indent;
    }
    if (changed('widthKind', 'width')) {
        const width = widthFrom(form.widthKind, form.width, 'Preferred width');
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
        const width = widthFrom(form.columnKind, form.column, 'Column width');
        if ('error' in width) return width;
        patch.columns = { from: t.from_col, to: t.to_col, width };
    }
    if (changed('vertical') && form.vertical !== '') {
        patch.cells = {
            from_row: t.from_row,
            from_col: t.from_col,
            to_row: t.to_row,
            to_col: t.to_col,
            vertical: form.vertical,
        };
    }
    return { patch: Object.keys(patch).length > 0 ? patch : undefined };
}
