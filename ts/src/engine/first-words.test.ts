/* Issue #1156 - the words by which the recovery bar names a kept document. */
import { describe, expect, it } from 'vitest';
import { FIRST_WORDS_CHARS, FirstWords, cutWords } from './first-words';
import type { A11yNode, A11yPatch } from './types';

const p = (...texts: string[]): A11yNode => ({
    kind: 'PARAGRAPH',
    direction: 'Ltr',
    resolved_direction: 'Ltr',
    runs: texts.map((text) => ({ text, bold: false, italic: false, underline: false })),
});
const table = (...cells: A11yNode[][]): A11yNode => ({
    kind: 'TABLE',
    block_index: 0,
    rows: [
        {
            cells: cells.map((nodes, col) => ({ row: 0, col, row_span: 1, col_span: 1, nodes })),
        },
    ],
});
const replace = (...nodes: A11yNode[]): A11yPatch => ({ type: 'REPLACE', tree: { nodes } });

describe('the first words of a document', () => {
    it('are those of its first paragraph with text', () => {
        const words = new FirstWords();
        expect(words.apply([replace(p(''), p(' \u00a0'), p('Dear ', 'Sir'), p('More'))])).toBe(
            'Dear Sir',
        );
        expect(words.apply([replace(p(''))])).toBe('');
    });

    it('may stand in a cell or in a text box, not in a header or a note', () => {
        const letterhead: A11yNode = {
            kind: 'STORY',
            header: true,
            rid: 'rId1',
            nodes: [p('Letterhead')],
        };
        const box: A11yNode = {
            kind: 'TEXT_BOX',
            id: '0@0',
            name: undefined,
            description: undefined,
            nodes: [p('Title')],
        };
        const words = new FirstWords();
        expect(words.apply([replace(letterhead, p('\ufffc'), box, p('Text'))])).toBe('Title');
        expect(words.apply([replace(table([p('')], [p(''), table([p('In a cell')])]))])).toBe(
            'In a cell',
        );
    });

    it('follow the edits', () => {
        const words = new FirstWords();
        words.apply([replace(p(''), p('Second'))]);
        expect(words.apply([{ type: 'UPDATE', index: 0, node: p('First') }])).toBe('First');
        expect(words.apply([{ type: 'INSERT', index: 0, node: p('Before') }])).toBe('Before');
        expect(
            words.apply([
                { type: 'REMOVE', index: 0 },
                { type: 'REMOVE', index: 0 },
            ]),
        ).toBe('Second');
        expect(
            words.apply([
                { type: 'SHIFT', index: 0, count: 1, by: 1 },
                { type: 'RELABEL', index: 0, markers: ['1.'] },
            ]),
            'what moves no text changes nothing',
        ).toBe('Second');
    });
});

describe('cutWords', () => {
    it('leaves a short text whole, its white space in one piece', () => {
        const sixty = 'x'.repeat(FIRST_WORDS_CHARS);
        expect(cutWords(sixty)).toBe(sixty);
        expect(cutWords('  a\t\tb\u2028c\ufffc d ')).toBe('a b c d');
    });

    it('cuts between two words, and what was cut is said', () => {
        const text = 'Minutes of the meeting on the new library, its rooms, and the open questions';
        expect(cutWords(text)).toBe('Minutes of the meeting on the new library, its rooms, and…');
        expect(cutWords('one two, '.padEnd(80, 'x'))).toBe('one two…');
        const fits = `${'x'.repeat(FIRST_WORDS_CHARS - 1)} y`;
        expect(cutWords(fits)).toBe(`${'x'.repeat(FIRST_WORDS_CHARS - 1)}…`);
        expect(cutWords(fits)).toHaveLength(FIRST_WORDS_CHARS);
    });

    it('cuts Arabic between two words too', () => {
        const text = 'محضر اجتماع اللجنة المكلفة بمتابعة مشروع المكتبة العامة الجديدة في المدينة';
        const cut = cutWords(text);
        expect(cut.length).toBeLessThanOrEqual(FIRST_WORDS_CHARS);
        expect(text.startsWith(`${cut.slice(0, -1)} `)).toBe(true);
        expect(cut.split(' ').length).toBeGreaterThan(5);
    });

    it('cuts a word that is too long between two characters', () => {
        const family = '👩‍👩‍👧‍👦';
        const cut = cutWords(family.repeat(20));
        expect(cut).toBe(`${family.repeat(Math.floor(59 / family.length))}…`);
        expect(cutWords('漢'.repeat(100))).toBe(`${'漢'.repeat(59)}…`);
    });
});
