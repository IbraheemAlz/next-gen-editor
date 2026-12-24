import { describe, expect, it } from 'vitest';
import { PAPERS, paperOf, samePaper } from './paperSizes';

describe('paperSizes (issue #863)', () => {
    it('knows a paper lying either way', () => {
        expect(paperOf({ width: 612, height: 792 })?.id).toBe('letter');
        expect(paperOf({ width: 792, height: 612 })?.id).toBe('letter');
        expect(paperOf({ width: 595.3, height: 841.9 })?.id).toBe('a4');
        /* A4 as LibreOffice rounds it, and as 210 x 297 mm exactly. */
        expect(paperOf({ width: 595.35, height: 842 })?.id).toBe('a4');
        expect(paperOf({ width: 595.276, height: 841.89 })?.id).toBe('a4');
    });

    it('has no name for a size of its own', () => {
        expect(paperOf({ width: 600, height: 800 })).toBeUndefined();
        expect(paperOf({ width: 612, height: 612 })).toBeUndefined();
    });

    it('a sheet turned over is the same sheet', () => {
        expect(samePaper({ width: 612, height: 792 }, { width: 792, height: 612.02 })).toBe(true);
        expect(samePaper({ width: 612, height: 792 }, { width: 612, height: 792.1 })).toBe(false);
    });

    it('keeps its papers apart, each upright', () => {
        for (const p of PAPERS) {
            expect(p.width, p.id).toBeLessThan(p.height);
            expect(paperOf(p), p.id).toBe(p);
        }
    });
});
