import { describe, expect, it } from 'vitest';
import { rulerTicks, type RulerArea } from './rulerTicks';

const A4 = 595.3;
/** The numbers, and how many points each stands from the page's left edge. */
const numbers = (area: RulerArea, pxPerPt = 1): [string, number][] =>
    rulerTicks(area, pxPerPt)
        .filter((tick) => tick.label !== '')
        .map((tick) => [tick.label, Math.round(tick.x * 100) / 100]);

describe('the marks of the ruler (#1313)', () => {
    it('counts from the left margin, though it is no whole number of inches', () => {
        const area = { pageWidth: A4, textLeft: 90, textWidth: A4 - 90 - 72, rtl: false };
        expect(numbers(area)).toEqual([1, 2, 3, 4, 5, 6].map((n) => [String(n), 90 + 72 * n]));
    });

    it('counts from the right margin of A4 in a right-to-left paragraph', () => {
        const area = { pageWidth: A4, textLeft: 72, textWidth: A4 - 144, rtl: true };
        const edge = A4 - 72;
        expect(numbers(area)).toEqual(
            [6, 5, 4, 3, 2, 1].map((n) => [String(n), Math.round((edge - 72 * n) * 100) / 100]),
        );
    });

    it('goes on to both edges of the page, without numbers, and has none at the margin', () => {
        for (const rtl of [false, true]) {
            const area = { pageWidth: A4, textLeft: 90, textWidth: A4 - 162, rtl };
            const ticks = rulerTicks(area, 1);
            expect(ticks[0]!.x).toBeGreaterThanOrEqual(0);
            expect(ticks[0]!.x).toBeLessThan(9);
            expect(ticks.at(-1)!.x).toBeLessThanOrEqual(A4);
            expect(ticks.at(-1)!.x).toBeGreaterThan(A4 - 9);
            const edge = rtl ? A4 - 72 : 90;
            const there = ticks.find((tick) => Math.abs(tick.x - edge) < 0.01);
            expect(there).toMatchObject({ major: true, label: '' });
            expect(ticks.map((tick) => tick.label)).not.toContain('0');
        }
    });

    it('grows with the zoom, and counts from a cell that begins outside the page', () => {
        const area = { pageWidth: 612, textLeft: 72, textWidth: 468, rtl: false };
        expect(numbers(area, 2)[0]).toEqual(['1', 288]);
        const wide = { pageWidth: 612, textLeft: -20, textWidth: 200, rtl: false };
        expect(numbers(wide)).toEqual([
            ['1', 52],
            ['2', 124],
        ]);
        expect(rulerTicks(wide, 1)[0]!.x).toBeGreaterThanOrEqual(0);
    });
});
