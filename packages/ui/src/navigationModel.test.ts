import { describe, expect, it } from 'vitest';
import type { OutlineHeading } from '@nge/core';
import type { FindResults } from './findSession';
import {
    countLine,
    currentHeading,
    listedHeadings,
    optionsLine,
    outcomeLines,
    paneKey,
} from './navigationModel';

/* Issue #845 — what the Navigation pane says and lists, and its keys. */

const results = (count: number, current?: number): FindResults => ({
    count,
    current,
    firstRow: 0,
    rows: [],
    revision: 1,
});

const block = (idx: number) => ({ kind: 'BLOCK' as const, idx });
const heading = (idx: number, text: string, level = 1, number?: string): OutlineHeading => ({
    path: { steps: [block(idx)] },
    level,
    text,
    ...(number === undefined ? {} : { number }),
});

describe('navigationModel', () => {
    it('counts', () => {
        expect(countLine(undefined)).toBe('');
        expect(countLine(results(0))).toBe('No results');
        expect(countLine(results(1))).toBe('1 result');
        expect(countLine(results(5))).toBe('5 results');
        expect(countLine(results(5, 0))).toBe('Result 1 of 5');
        expect(countLine(results(12345, 999))).toBe('Result 1,000 of 12,345');
    });

    it('opens on the letter of the layout, else on the key', () => {
        const press = (key: string, code: string, held: object = { ctrlKey: true }) =>
            paneKey(
                { key, code, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...held },
                false,
            );
        expect(press('f', 'KeyF')).toBe('find');
        expect(press('F', 'KeyF'), 'Caps Lock').toBe('find');
        expect(press('h', 'KeyH', { metaKey: true })).toBe('replace');
        expect(press('f', 'KeyY'), 'Dvorak').toBe('find');
        expect(press('u', 'KeyF'), 'Dvorak').toBeUndefined();
        expect(press('ب', 'KeyF'), 'Arabic').toBe('find');
        expect(press('أ', 'KeyH'), 'Arabic').toBe('replace');
        expect(press('F', 'KeyF', { ctrlKey: true, shiftKey: true })).toBeUndefined();
        expect(press('f', 'KeyF', {}), 'typed').toBeUndefined();
        expect(press('đ', 'KeyF', { ctrlKey: true, altKey: true }), 'AltGr').toBeUndefined();
    });

    it('goes on with F3, and back with Shift+F3 in the pane only', () => {
        const press = (inPane: boolean, held: object = {}) =>
            paneKey(
                {
                    key: 'F3',
                    code: 'F3',
                    ctrlKey: false,
                    metaKey: false,
                    altKey: false,
                    shiftKey: false,
                    ...held,
                },
                inPane,
            );
        expect(press(false)).toBe('NEXT');
        expect(press(true)).toBe('NEXT');
        expect(press(true, { shiftKey: true })).toBe('PREVIOUS');
        expect(press(false, { shiftKey: true }), 'Change Case').toBeUndefined();
        expect(press(false, { ctrlKey: true })).toBeUndefined();
        expect(press(false, { altKey: true })).toBeUndefined();
    });

    it('names the options that are on', () => {
        const none = {
            matchCase: false,
            wholeWords: false,
            matchHarakat: false,
            sameLetters: false,
        };
        expect(optionsLine(none)).toBe('');
        expect(optionsLine({ ...none, wholeWords: true })).toBe('(Whole words only)');
        expect(optionsLine({ ...none, matchCase: true, wholeWords: true })).toBe(
            '(Match case, Whole words only)',
        );
    });

    it('says what Replace All did', () => {
        const o = { from: 'zcat', to: 'zdog', replaced: 2, skipped: 0 };
        expect(outcomeLines(o)).toEqual({
            title: 'All done!',
            lines: ["'zcat' was replaced with 'zdog' in 2 places."],
        });
        expect(outcomeLines({ ...o, to: '', replaced: 1 }).lines).toEqual([
            "'zcat' was removed in 1 place.",
        ]);
        expect(outcomeLines({ ...o, skipped: 1 }).lines[1]).toBe(
            '1 place in a protected part of the document stayed as before.',
        );
        expect(outcomeLines({ ...o, replaced: 0, skipped: 3 }).title).toBe('Nothing was replaced');
    });

    const inTable: OutlineHeading = {
        path: { steps: [block(4), { kind: 'CELL', row: 0, col: 0 }, block(0)] },
        level: 1,
        text: 'In a table',
    };
    const all = [
        heading(1, 'Introduction', 1, '1.'),
        heading(3, 'Scope', 2, '1.1'),
        inTable,
        heading(9, 'كِتـاب', 1),
    ];

    it('lists the headings outside tables that hold the text', () => {
        const texts = (filter: string) => listedHeadings(all, filter).map((h) => h.text);
        expect(texts('')).toEqual(['Introduction', 'Scope', 'كِتـاب']);
        expect(texts(' sco ')).toEqual(['Scope']);
        expect(texts('1.')).toEqual(['Introduction', 'Scope']);
        expect(texts('كتاب')).toEqual(['كِتـاب']);
        expect(texts('x')).toEqual([]);
    });

    it('marks the heading the caret is under', () => {
        const at = (idx: number) => currentHeading(all, { steps: [block(idx)] })?.text;
        expect(at(0)).toBeUndefined();
        expect(at(1)).toBe('Introduction');
        expect(at(2)).toBe('Introduction');
        expect(at(5), 'a heading in a table opens no part').toBe('Scope');
        expect(at(12)).toBe('كِتـاب');
        expect(currentHeading(all, undefined)).toBeUndefined();
    });
});
