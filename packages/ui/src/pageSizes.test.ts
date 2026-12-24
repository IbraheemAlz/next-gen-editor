import { describe, expect, it } from 'vitest';
import { laid, PAGE_SIZES, pageSizeOf, paperLabel, samePaper, upright } from './pageSizes';

const paper = (label: string) => PAGE_SIZES.find((s) => s.label === label)!.paper;

describe('page sizes (#998)', () => {
    it('are the sheets their names say', () => {
        const mm = (pt: number) => Math.round((pt / 72) * 25.4);
        const metric = ['A3', 'A4', 'A5', 'B4 (JIS)', 'B5 (JIS)'].map((label) => [
            label,
            mm(paper(label).width),
            mm(paper(label).height),
        ]);
        expect(metric).toEqual([
            ['A3', 297, 420],
            ['A4', 210, 297],
            ['A5', 148, 210],
            ['B4 (JIS)', 257, 364],
            ['B5 (JIS)', 182, 257],
        ]);
        const inches = ['Letter', 'Tabloid', 'Legal', 'Statement', 'Executive'].map((label) =>
            paperLabel(paper(label)),
        );
        expect(inches).toEqual([
            '8.5" x 11"',
            '11" x 17"',
            '8.5" x 14"',
            '5.5" x 8.5"',
            '7.25" x 10.5"',
        ]);
        for (const { label, paper: p } of PAGE_SIZES) expect(upright(p), label).toEqual(p);
    });

    it('are recognised however the page lies and whatever program wrote it', () => {
        for (const { id, paper: p } of PAGE_SIZES) {
            expect(pageSizeOf(p)).toBe(id);
            expect(pageSizeOf(laid(p, 'Landscape'))).toBe(id);
        }
        expect(pageSizeOf({ width: 595, height: 842 })).toBe('a4');
        expect(pageSizeOf({ width: 600, height: 842 })).toBeUndefined();
    });

    it('are compared by the sheet', () => {
        expect(samePaper(paper('A4'), laid(paper('A4'), 'Landscape'))).toBe(true);
        expect(samePaper(paper('A4'), { width: 595, height: 842 })).toBe(false);
        expect(laid(laid(paper('A4'), 'Landscape'), 'Portrait')).toEqual(paper('A4'));
    });
});
