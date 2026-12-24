import { describe, expect, it } from 'vitest';
import type { ChartKind } from '@nge/core';
import { cellText, exampleSheet, fromSheet } from './chartData';

/* Issue #947 - the example numbers a new chart begins with. */

const example = (kind: ChartKind) =>
    exampleSheet(
        kind,
        (n) => `Series ${n}`,
        (n) => `Category ${n}`,
    );

describe('the example of a new chart', () => {
    it.each<ChartKind>(['column', 'bar', 'line', 'area'])('%s: three series', (kind) => {
        expect(fromSheet(example(kind))).toEqual({
            categories: ['Category 1', 'Category 2', 'Category 3', 'Category 4'],
            series: [
                { name: 'Series 1', values: [4.3, 2.5, 3.5, 4.5] },
                { name: 'Series 2', values: [2.4, 4.4, 1.8, 2.8] },
                { name: 'Series 3', values: [2, 2, 3, 5] },
            ],
        });
    });

    it.each<ChartKind>(['pie', 'doughnut'])('%s: one series, a slice per number', (kind) => {
        const sheet = example(kind);
        expect(sheet.series.map((s) => s.name)).toEqual(['Series 1']);
        expect(sheet.series[0]!.cells).toEqual(['8.2', '3.2', '1.4', '1.2']);
        expect(cellText(sheet, 3, 0)).toBe('Category 4');
    });

    it('names no series of an older chart', () => {
        expect(example('column').series.every((s) => s.source === undefined)).toBe(true);
    });
});
