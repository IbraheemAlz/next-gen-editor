import { describe, expect, it } from 'vitest';
import type { ListFormat } from '@nge/core';
import { isShown, numberRows } from './listFormats';

describe('the formats the list menus offer (#1221)', () => {
    it('puts those of the script of the paragraph first', () => {
        expect(numberRows(false)[0]!.sample).toBe('1.  2.  3.');
        expect(numberRows(true)[0]!.sample).toBe('١.  ٢.  ٣.');
        expect(numberRows(true).map((r) => r.dir).lastIndexOf('rtl')).toBe(3);
        const all = (rtl: boolean) => numberRows(rtl).map((r) => r.sample).sort();
        expect(all(true)).toEqual(all(false));
        expect(new Set(all(true)).size).toBe(12);
    });

    it('knows the one a list has', () => {
        const rows = numberRows(true);
        for (const { format } of rows) {
            expect(rows.filter((r) => isShown(format, r.format))).toHaveLength(1);
        }
        const bullet: ListFormat = { type: 'BULLET', text: '•' };
        expect(rows.some((r) => isShown(bullet, r.format))).toBe(false);
        expect(isShown(bullet, { type: 'BULLET', text: '•' })).toBe(true);
        expect(isShown(bullet, { type: 'BULLET', text: '–' })).toBe(false);
        expect(isShown(undefined, bullet)).toBe(false);
    });
});
