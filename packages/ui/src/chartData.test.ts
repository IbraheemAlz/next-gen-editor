import { describe, expect, it } from 'vitest';
import type { ChartData } from '@nge/core';
import {
    cellNumber,
    cellText,
    fromSheet,
    rowsShown,
    toSheet,
    withCell,
    withPasted,
    withRow,
    withSeries,
    withoutRow,
    withoutSeries,
} from './chartData';

/* Issue #947 — the numbers of a chart as a sheet of text. */

const DATA: ChartData = {
    kind: 'column',
    title: 'Sales',
    legend: 'bottom',
    labels: false,
    categories: ['Q1', 'Q2'],
    series: [
        { name: 'North', values: [4.3, undefined], source: 0 },
        { name: 'South', values: [-2, 0], source: 1 },
    ],
};
const name = (n: number): string => `Series ${n + 1}`;

describe('what a cell says', () => {
    it.each([
        ['', null],
        [' ', null],
        ['12', 12],
        ['-4.50', -4.5],
        ['\u22124', -4],
        ['1,234,567.8', 1234567.8],
        ['1 234', 1234],
        ['1,234', 1234],
        ['12,34,567', 1234567],
        ['1,5', 1.5],
        ['-0,250', -0.25],
        ['12,5 %', 0.125],
        ['1 234,5', 1234.5],
        ['1.234,56', 1234.56],
        ['1.234.567', 1234567],
        ['7%', 0.07],
        ['.5', 0.5],
        ['1e3', 1000],
        ['١٢٣٫٤', 123.4],
        ['١٬٢٣٤', 1234],
        ['٢٥٪', 0.25],
        ['\u200f۴۵', 45],
        ['abc', undefined],
        ['1.2.3', undefined],
        ['1,2,3', undefined],
        ['1,5.5', undefined],
        ['1.5,5', undefined],
        ['12 kg', undefined],
        ['1e999', undefined],
        ['%', undefined],
        ['-', undefined],
    ])('%j', (text, value) => {
        expect(cellNumber(text)).toBe(value);
    });
});

describe('the sheet', () => {
    it('says what the chart says, and gives it back', () => {
        const sheet = toSheet(DATA);
        expect(cellText(sheet, 0, 1)).toBe('4.3');
        expect(cellText(sheet, 1, 1)).toBe('');
        expect(cellText(sheet, -1, 2)).toBe('South');
        expect(cellText(sheet, 1, 0)).toBe('Q2');
        expect(fromSheet(sheet)).toEqual({ categories: DATA.categories, series: DATA.series });
    });

    it('names the first cell that is no number', () => {
        const sheet = withCell(toSheet(DATA), 1, 2, 'two');
        expect(fromSheet(sheet)).toEqual({ row: 1, series: 1 });
    });

    it('takes rows and series in and out, never the last one', () => {
        const more = withSeries(withRow(toSheet(DATA), 1), 1, 'New');
        expect(more.categories).toEqual(['Q1', '', 'Q2']);
        expect(more.series.map((s) => [s.name, s.cells, s.source])).toEqual([
            ['North', ['4.3', '', ''], 0],
            ['New', ['', '', ''], undefined],
            ['South', ['-2', '', '0'], 1],
        ]);
        const less = withoutSeries(withoutSeries(withoutRow(withoutRow(more, 0), 0), 0), 0);
        expect(less.categories).toEqual(['Q2']);
        expect(less.series.map((s) => s.name)).toEqual(['South']);
        expect(withoutRow(less, 0)).toBe(less);
        expect(withoutSeries(less, 0)).toBe(less);
    });

    it('takes what a spreadsheet copied, and grows for it', () => {
        const sheet = withPasted(toSheet(DATA), 1, 1, '1\t2\t3\r\n4\t5\t6\r\n', name)!;
        expect(sheet.categories).toEqual(['Q1', 'Q2', '']);
        expect(sheet.series.map((s) => [s.name, ...s.cells])).toEqual([
            ['North', '4.3', '1', '4'],
            ['South', '-2', '2', '5'],
            ['Series 3', '', '3', '6'],
        ]);
        /* Names and categories with the numbers. */
        const all = withPasted(toSheet(DATA), -1, 0, '\tEast\nA\t7', name)!;
        expect([all.series[0]!.name, all.categories[0], all.series[0]!.cells[0]]).toEqual([
            'East',
            'A',
            '7',
        ]);
        expect(withPasted(sheet, 0, 0, 'one word', name)).toBeUndefined();
    });

    it('draws the rows that are seen and a few more', () => {
        expect(rowsShown(4, 0, 300, 28)).toEqual({ from: 0, to: 4 });
        expect(rowsShown(4096, 28 * 1000, 280, 28)).toEqual({ from: 992, to: 1018 });
        expect(rowsShown(10, 28 * 4000, 280, 28)).toEqual({ from: 9, to: 10 });
    });
});
