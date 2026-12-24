import { describe, expect, it } from 'vitest';
import type { OutlineBookmark } from '@nge/core';
import {
    bookmarkLabel,
    bookmarkNamed,
    nameProblem,
    shownBookmarks,
} from './bookmarkModel';

const at = { path: { steps: [{ kind: 'BLOCK' as const, idx: 0 }] }, offset: 0 };
const ALL: OutlineBookmark[] = [
    { name: 'Total', at },
    { name: '_Toc100000001', hidden: true, at },
    { name: 'address', area: 'Header', at },
    { name: 'فصل', at },
];
const names = (list: OutlineBookmark[]) => list.map((b) => b.name);

describe('the bookmark list', () => {
    it('is in document order or by name, hidden ones only when asked for', () => {
        expect(names(shownBookmarks(ALL, 'location', false))).toEqual(['Total', 'address', 'فصل']);
        expect(names(shownBookmarks(ALL, 'name', false))).toEqual(['address', 'Total', 'فصل']);
        expect(names(shownBookmarks(ALL, 'location', true))).toEqual(names(ALL));
    });

    it('finds a name whatever its case and says where a bookmark is', () => {
        expect(bookmarkNamed(ALL, ' TOTAL ')?.name).toBe('Total');
        expect(bookmarkNamed(ALL, 'Tot')).toBeUndefined();
        expect(ALL.map(bookmarkLabel)[2]).toBe('address (header)');
        expect(ALL.map(bookmarkLabel)[0]).toBe('Total');
    });
});

describe('a bookmark name', () => {
    it('is a letter, then letters, digits and underscores', () => {
        for (const good of ['a', 'Total_2', 'فصل_١', 'Überblick', 'x'.repeat(40)]) {
            expect(nameProblem(good), good).toBeUndefined();
        }
        const bad: [string, string][] = [
            ['', 'Enter a name'],
            ['1st', 'starts with a letter'],
            ['_Hidden', 'starts with a letter'],
            ['two words', 'no spaces'],
            ['semi;colon', 'only letters'],
            ['x'.repeat(41), 'at most 40'],
        ];
        for (const [name, why] of bad) expect(nameProblem(name), name).toContain(why);
    });
});
