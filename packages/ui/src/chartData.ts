/**
 * Issue #947 — the numbers of a chart as a sheet of text: what the cells of
 * "Edit Chart Data" show, what is typed into them, what goes back. Pure, no
 * DOM (`ChartDataDialog` draws it).
 */
import type { ChartData, ChartKind, ChartSeriesData } from '@nge/core';
import { plainNumber } from './typedNumber';

/** One series: a column of the sheet. */
export interface SheetSeries {
    readonly name: string;
    /** One text per row; empty = an empty cell. */
    readonly cells: readonly string[];
    /** Which series of the chart it was; a new one has none. */
    readonly source?: number;
}

/** The sheet: a column of categories, a column per series. */
export interface Sheet {
    readonly categories: readonly string[];
    readonly series: readonly SheetSeries[];
}

/** The most rows and series the engine takes. */
export const MAX_ROWS = 4096;
export const MAX_SERIES = 255;

/** Thousands set apart by commas: "1,234.5", in India "12,34,567". */
const COMMAS = /^[+-]?[1-9]\d{0,2}(,\d{2,3})*,\d{3}(\.\d*)?(e[+-]?\d+)?$/i;
/** By points, as in German: "1.234,5", "1.234.567". */
const POINTS = /^[+-]?[1-9]\d{0,2}((\.\d{3})+,\d*|(\.\d{3}){2,})$/;

/** The number a cell says: `null` for an empty one, `undefined` for a text
 *  that is no number. Thousands may be set apart, a percent sign divides by a
 *  hundred, Arabic digits and separators count like the others. A comma that
 *  sets no thousands apart is a decimal point, as in every other box: "1,5" is
 *  not 15. */
export function cellNumber(text: string): number | null | undefined {
    /* Signs that say nothing about the number: spaces, the Arabic mark between
       thousands, marks of direction. */
    const plain = plainNumber(text)
        .replaceAll('\u2212', '-')
        .replace(/[\s\u066c\u200e\u200f\u061c]/g, '');
    if (plain === '') return null;
    const percent = /[%\u066a]$/.test(plain);
    const written = percent ? plain.slice(0, -1) : plain;
    const apart = COMMAS.test(written) ? ',' : POINTS.test(written) ? '.' : undefined;
    const digits = (apart ? written.replaceAll(apart, '') : written).replace(',', '.');
    if (!/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(digits)) return undefined;
    const value = Number(digits) / (percent ? 100 : 1);
    /* 0.07 and not 0.07000000000000001. */
    const exact = percent ? Number(value.toPrecision(15)) : value;
    return Number.isFinite(exact) ? exact : undefined;
}

/** Word's example numbers of a new chart: a column per series. */
const EXAMPLE = [
    [4.3, 2.5, 3.5, 4.5],
    [2.4, 4.4, 1.8, 2.8],
    [2, 2, 3, 5],
];
/** Those of a chart of slices, which shows one series. */
const EXAMPLE_ROUND = [[8.2, 3.2, 1.4, 1.2]];

/** What a new chart of the kind `kind` shows until somebody types. */
export function exampleSheet(
    kind: ChartKind,
    seriesName: (n: number) => string,
    categoryName: (n: number) => string,
): Sheet {
    const columns = kind === 'pie' || kind === 'doughnut' ? EXAMPLE_ROUND : EXAMPLE;
    return {
        categories: columns[0]!.map((_, i) => categoryName(i + 1)),
        series: columns.map((values, i) => ({
            name: seriesName(i + 1),
            cells: values.map(String),
        })),
    };
}

export const toSheet = (data: ChartData): Sheet => ({
    categories: data.categories,
    series: data.series.map((s) => ({
        name: s.name,
        cells: data.categories.map((_, row) => {
            const value = s.values[row];
            return value === undefined || value === null ? '' : String(value);
        }),
        ...(s.source === undefined ? {} : { source: s.source }),
    })),
});

/** A cell by its row and series. */
export interface CellPlace {
    readonly row: number;
    readonly series: number;
}

/** What goes to the engine, or the first cell that is no number. */
export function fromSheet(
    sheet: Sheet,
): { categories: string[]; series: ChartSeriesData[] } | CellPlace {
    const series: ChartSeriesData[] = [];
    for (const [at, s] of sheet.series.entries()) {
        const values: (number | undefined)[] = [];
        for (const [row, text] of s.cells.entries()) {
            const value = cellNumber(text);
            if (value === undefined) return { row, series: at };
            values.push(value ?? undefined);
        }
        series.push({
            name: s.name,
            values,
            ...(s.source === undefined ? {} : { source: s.source }),
        });
    }
    return { categories: [...sheet.categories], series };
}

const put = <T>(list: readonly T[], at: number, value: T): T[] =>
    list.map((old, i) => (i === at ? value : old));
const without = <T>(list: readonly T[], at: number): T[] => list.filter((_, i) => i !== at);
const inserted = <T>(list: readonly T[], at: number, value: T): T[] => [
    ...list.slice(0, at),
    value,
    ...list.slice(at),
];

/** `text` in the cell of `row` and `column`: row -1 is the names, column 0
 *  the categories. */
export function withCell(sheet: Sheet, row: number, column: number, text: string): Sheet {
    if (column === 0) {
        return row < 0 ? sheet : { ...sheet, categories: put(sheet.categories, row, text) };
    }
    const s = sheet.series[column - 1];
    if (!s) return sheet;
    const next = row < 0 ? { ...s, name: text } : { ...s, cells: put(s.cells, row, text) };
    return { ...sheet, series: put(sheet.series, column - 1, next) };
}

export const cellText = (sheet: Sheet, row: number, column: number): string => {
    if (column === 0) return sheet.categories[row] ?? '';
    const s = sheet.series[column - 1];
    return (row < 0 ? s?.name : s?.cells[row]) ?? '';
};

/** An empty row in front of the row `at`. */
export function withRow(sheet: Sheet, at: number): Sheet {
    if (sheet.categories.length >= MAX_ROWS) return sheet;
    return {
        categories: inserted(sheet.categories, at, ''),
        series: sheet.series.map((s) => ({ ...s, cells: inserted(s.cells, at, '') })),
    };
}

/** The last row stays: a chart without one shows nothing. */
export function withoutRow(sheet: Sheet, at: number): Sheet {
    if (sheet.categories.length < 2) return sheet;
    return {
        categories: without(sheet.categories, at),
        series: sheet.series.map((s) => ({ ...s, cells: without(s.cells, at) })),
    };
}

/** An empty series called `name` in front of the series `at`. */
export function withSeries(sheet: Sheet, at: number, name: string): Sheet {
    if (sheet.series.length >= MAX_SERIES) return sheet;
    const cells = sheet.categories.map(() => '');
    return { ...sheet, series: inserted(sheet.series, at, { name, cells }) };
}

export const withoutSeries = (sheet: Sheet, at: number): Sheet =>
    sheet.series.length < 2 ? sheet : { ...sheet, series: without(sheet.series, at) };

/** The cells of `text`, copied from a spreadsheet, from the cell at `row` and
 *  `column` on; the sheet grows for them. `undefined` for one text alone,
 *  which goes where the caret is. */
export function withPasted(
    sheet: Sheet,
    row: number,
    column: number,
    text: string,
    nameOf: (series: number) => string,
): Sheet | undefined {
    const lines = text.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n');
    const cells = lines.map((line) => line.split('\t'));
    if (cells.length === 1 && cells[0]!.length === 1) return undefined;
    let out = sheet;
    const rows = Math.min(row + cells.length, MAX_ROWS);
    const columns = Math.min(column + Math.max(...cells.map((c) => c.length)), MAX_SERIES + 1);
    if (rows > out.categories.length) {
        const more = Array<string>(rows - out.categories.length).fill('');
        out = {
            categories: [...out.categories, ...more],
            series: out.series.map((s) => ({ ...s, cells: [...s.cells, ...more] })),
        };
    }
    while (out.series.length + 1 < columns) {
        out = withSeries(out, out.series.length, nameOf(out.series.length));
    }
    const said = (r: number, c: number): string | undefined => cells[r - row]?.[c - column];
    return {
        categories: out.categories.map((old, r) => said(r, 0) ?? old),
        series: out.series.map((s, i) => ({
            ...s,
            name: said(-1, i + 1) ?? s.name,
            cells: s.cells.map((old, r) => said(r, i + 1) ?? old),
        })),
    };
}

/** The rows that are drawn of `count`: what the box shows and some more. */
export function rowsShown(
    count: number,
    top: number,
    height: number,
    rowHeight: number,
): { from: number; to: number } {
    const EXTRA = 8;
    const from = Math.max(0, Math.floor(top / rowHeight) - EXTRA);
    const to = Math.min(count, Math.ceil((top + height) / rowHeight) + EXTRA);
    return { from: Math.min(from, Math.max(0, to - 1)), to };
}
