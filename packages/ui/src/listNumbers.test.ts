import { describe, expect, it } from 'vitest';
import type { BlockPath, ReferenceTarget } from '@nge/core';
import { numberingHere } from './listNumbers';

const at = (idx: number): BlockPath => ({ steps: [{ kind: 'BLOCK', idx }] });

/** Items as `number text`, a level more for every `>` in front. */
const listed = (...rows: string[]): ReferenceTarget[] =>
    rows.map((row, i) => {
        const level = 1 + (/^>*/.exec(row)?.[0].length ?? 0);
        const text = row.replace(/^>*#?/, '');
        const target = { at: { path: at(i), offset: 0 }, text, level };
        return { kind: 'NumberedItem', ...target } as ReferenceTarget;
    });

const can = (rows: string[], i: number) => {
    const here = numberingHere(listed(...rows), at(i));
    return here && [here.restart && 'restart', here.resume && 'resume'].filter(Boolean).join(' ');
};

describe('numberingHere', () => {
    it('the first list can only be restarted, and not where it starts', () => {
        const rows = ['1. a', '2. b', '3. c'];
        expect(rows.map((_, i) => can(rows, i))).toEqual(['', 'restart', 'restart']);
    });

    it('a list behind another one can go on with it', () => {
        const rows = ['1. a', '2. b', '1. c', '2. d'];
        expect(rows.map((_, i) => can(rows, i))).toEqual([
            '',
            'restart',
            'resume',
            'restart resume',
        ]);
    });

    it('the items under an item begin at 1 of themselves', () => {
        const rows = ['1. a', '>a) b', '>b) c', '2. d', '>a) e', '>b) f'];
        expect(rows.map((_, i) => can(rows, i))).toEqual(['', '', 'restart', 'restart', '', 'restart']);
        /* Started again by hand. */
        expect(can(['1. a', '>a) b', '>a) c'], 2)).toBe('resume');
    });

    it('reads the last part of a number, in every script', () => {
        expect(can(['1 a', '>1.1 b', '>1.2 c'], 1)).toBe('');
        expect(can(['1 a', '>1.1 b', '>1.2 c'], 2)).toBe('restart');
        expect(can(['١. أ', '٢. ب'], 0)).toBe('');
        expect(can(['١. أ', '٢. ب'], 1)).toBe('restart');
        expect(can(['I. a', 'II. b'], 0)).toBe('');
        /* The ninth letter is no Roman one. */
        expect(can(['h. a', 'i. b'], 1)).toBe('restart');
        expect(can(['i. a', 'ii. b'], 0)).toBe('');
    });

    it('numbered headings are a list of their own', () => {
        const rows = listed('1 Heading', '1. a', '2. b');
        const heading: ReferenceTarget = { ...rows[0]!, kind: 'Heading' };
        const targets = [rows[0]!, heading, rows[1]!, rows[2]!];
        expect(numberingHere(targets, at(1))).toEqual({ restart: false, resume: false });
        expect(numberingHere(targets, at(0))).toEqual({ restart: false, resume: false });
    });

    it('knows nothing about an item the list does not have', () => {
        expect(numberingHere(listed('1. a'), at(4))).toBeUndefined();
    });
});
