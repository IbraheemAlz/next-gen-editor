import { describe, expect, it } from 'vitest';
import type { CaptionNumber } from '@nge/core';
import { chapterPart, numbered, offeredLabels, sameLabel, suggested } from './captionModel';

const used = [
    {
        label: 'Figure',
        above: ['2', 'b', 'B', 'ii', 'II'],
        below: ['3', 'c', 'C', 'iii', 'III'],
    },
    { label: 'My Map', above: ['1', 'a', 'A', 'i', 'I'], below: ['1', 'a', 'A', 'i', 'I'] },
];

describe('captionModel (#866)', () => {
    it("offers Word's labels, the Arabic ones first in right-to-left text, then the document's", () => {
        expect(offeredLabels(used, false)).toEqual(['Figure', 'Table', 'Equation', 'My Map']);
        expect(offeredLabels(used, true)).toEqual([
            'شكل',
            'جدول',
            'معادلة',
            'Figure',
            'Table',
            'Equation',
            'My Map',
        ]);
    });

    it('takes labels as one when Word counts them together', () => {
        expect(sameLabel('My Map', ' my_map ')).toBe(true);
        expect(sameLabel('Map', 'Maps')).toBe(false);
    });

    it('suggests by what is selected', () => {
        const offered = offeredLabels(used, false);
        expect(suggested('Picture', false, offered, 'My Map')).toEqual({
            label: 'Figure',
            above: false,
        });
        expect(suggested('Table', true, offered, undefined)).toEqual({ label: 'جدول', above: true });
        expect(suggested('Text', false, offered, 'My Map').label).toBe('My Map');
        expect(suggested('Text', false, offered, 'Gone').label).toBe('Figure');
    });

    it('shows the number the caption will have', () => {
        const shown = (label: string, number: CaptionNumber, above = false, withoutLabel = false) =>
            numbered(used, { label, number, above, withoutLabel });
        expect(shown('figure', 'Arabic')).toBe('figure 3');
        expect(shown('Figure', 'UpperRoman', true)).toBe('Figure II');
        expect(shown('My_Map', 'LowerLetter')).toBe('My_Map a');
        expect(shown('Table', 'LowerLetter')).toBe('Table a');
        expect(shown('Figure', 'LowerRoman', false, true)).toBe('iii');
    });

    it('puts the number of the chapter in front (#1035)', () => {
        const chapter = { above: '1', below: '2' };
        const shown = (above: boolean, withoutLabel: boolean) =>
            numbered(used, {
                label: 'Figure',
                number: 'Arabic',
                above,
                withoutLabel,
                chapter: chapterPart(chapter, above, above ? 'Hyphen' : 'Period'),
            });
        expect(shown(true, false)).toBe('Figure 1-2');
        expect(shown(false, false)).toBe('Figure 2.3');
        expect(shown(false, true)).toBe('2.3');
        expect(chapterPart(chapter, true, 'EnDash')).toBe('1\u2013');
    });
});
