import { describe, expect, it } from 'vitest';
import type { ListFormat, ListFormatInUse } from '@nge/core';
import {
    BULLETS,
    documentCells,
    languageOf,
    levelCells,
    numberCells,
    sameFormat,
    type FormatCell,
} from './listFormats';

const first = (cells: readonly FormatCell[]) => cells.map((c) => c.markers[0]).join(' ');

describe('the formats the list menus offer (#1221)', () => {
    it('are those of Word for the web', () => {
        expect(first(BULLETS)).toBe('• ◦ ▪ ▫ ★ → + – ♦ ◊ ❖ ➢ ☺ ☹ ✓ × ❑');
        expect(first(numberCells(false))).toBe(
            'I. A. 1. a. i. I) A) 1) a) i) (I) (A) (1) (a) (i)',
        );
        expect(levelCells(false).map((c) => c.markers.join(' '))).toEqual([
            '1. 1.1. 1.1.1.',
            '1) a) i)',
            '❖ ➢ ▪',
        ]);
    });

    it('begin with those of Arabic text in a right-to-left paragraph', () => {
        const rtl = numberCells(true);
        expect(first(rtl.slice(0, 10))).toBe('١. أ. أ. ١ - أ - ١) أ) أ) (١) (أ)');
        expect(rtl[2]!.markers).toEqual(['أ.', 'ب.', 'ج.']);
        expect(rtl.slice(10)).toEqual(numberCells(false));
        expect(levelCells(true)[0]!.markers[2]).toBe('١.١.١.');
        expect(levelCells(true)).toHaveLength(5);
    });

    it('are read out in the language of their letters', () => {
        const read = (rtl: boolean) => numberCells(rtl).map((cell) => languageOf(cell.markers));
        expect(read(false).map((is) => is ?? '-').join(' ')).toBe(
            'en en - en en en en - en en en en - en en',
        );
        expect(new Set(read(true).slice(0, 10))).toEqual(new Set(['ar']));
        expect(languageOf(['Chapter 1', '1.1'])).toBe('en');
        expect(languageOf(['الفصل 1', '1.1'])).toBe('ar');
        expect(languageOf(['•'])).toBeUndefined();
    });

    it('are told apart', () => {
        const all = [...BULLETS, ...numberCells(true), ...levelCells(true)];
        for (const { format } of all) {
            expect(all.filter((c) => sameFormat(format, c.format))).toHaveLength(1);
        }
        expect(sameFormat(undefined, BULLETS[0]!.format)).toBe(false);
        expect(new Set(BULLETS.map((b) => b.name)).size).toBe(17);
    });

    it('show those of the document in the menu of their kind', () => {
        const bullet = (text: string): ListFormat => ({ type: 'BULLET', text });
        const used: ListFormatInUse[] = [
            { format: bullet('★'), first: ['★', '★', '★'] },
            {
                format: { type: 'NUMBER', format: 'decimalZero', before: 'No. ', after: '' },
                first: ['No. 01', 'No. 02', 'No. 03'],
            },
            { format: bullet('§'), first: ['§', '§', '§'] },
        ];
        expect(documentCells(used, 'BULLET')).toEqual([
            { format: bullet('★'), markers: ['★'], name: 'Star' },
            { format: bullet('§'), markers: ['§'] },
        ]);
        expect(documentCells(used, 'NUMBER')).toEqual([
            { format: used[1]!.format, markers: used[1]!.first },
        ]);
    });
});
