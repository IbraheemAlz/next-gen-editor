import { describe, expect, it } from 'vitest';
import { latestReading, sameWatermark } from './watermarkForm';

describe('the watermark dialog', () => {
    it('counts only the file chosen last, and none once it is closed', () => {
        const readings = latestReading();
        const first = readings.begin();
        expect(first()).toBe(true);
        const second = readings.begin();
        expect([first(), second()]).toEqual([false, true]);
        readings.drop();
        expect([first(), second()]).toEqual([false, false]);
        expect(readings.begin()()).toBe(true);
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
