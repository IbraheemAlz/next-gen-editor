import { describe, expect, it } from 'vitest';
import { latestReading, sameWatermark } from './watermarkForm';

describe('the watermark dialog', () => {
    it('counts only the file chosen last, and none once it is closed', () => {
        const readings = latestReading<string>();
        const first = readings.begin('a.png');
        expect(first()).toBe(true);
        const second = readings.begin('b.png');
        expect([first(), second()]).toEqual([false, true]);
        readings.drop();
        expect([first(), second()]).toEqual([false, false]);
        expect(readings.begin('c.png')()).toBe(true);
    });

    /* Issue #1347: OK pressed before the new picture had been read closed the
       dialog, and the old one stayed without a word. */
    it('knows the file being read, for an OK that does not wait for it', () => {
        const readings = latestReading<string>();
        expect(readings.file()).toBeUndefined();
        readings.begin('a.png');
        readings.begin('b.png');
        expect(readings.file()).toBe('b.png');
        readings.drop();
        expect(readings.file()).toBeUndefined();
    });

    it('knows a watermark nobody changed', () => {
        const color = { r: 0xc0, g: 0xc0, b: 0xc0, a: 255 };
        const was = {
            text: 'DRAFT',
            font: 'Calibri',
            color,
            semitransparent: true,
            diagonal: true,
        };
        expect(sameWatermark(was, { ...was, color: { ...color } })).toBe(true);
        const others = [
            { text: 'COPY' },
            { font: 'Arial' },
            { color: { ...color, g: 0 } },
            { semitransparent: false },
            { diagonal: false },
        ];
        for (const other of others) expect(sameWatermark(was, { ...was, ...other })).toBe(false);
    });
});
