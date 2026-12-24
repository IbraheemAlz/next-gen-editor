import { describe, expect, it } from 'vitest';
import type { RevisionSnapshot } from '@nge/core';
import { cardTone, changeCards } from './changeCards';

let id = 0;
/** One record; `change` is the first record of the change it is part of. */
const record = (extra: Partial<RevisionSnapshot>): RevisionSnapshot => ({
    block: 0,
    start: 0,
    end: 4,
    kind: 'insert',
    author: 'Bob',
    date: '',
    revision_id: ++id,
    ...extra,
});
const said = (...records: Partial<RevisionSnapshot>[]) =>
    changeCards(records.map((r) => record({ change: 1, ...r }))).map((c) =>
        [c.label, c.words, ...(c.by === undefined ? [] : [c.by])].join(' | '),
    );

describe('changeCards', () => {
    it('makes one card of the records of a change, in the order of the document', () => {
        const [a, b, c] = [
            record({ change: 7, text: 'one' }),
            record({ change: 9, text: 'other', author: 'Ann' }),
            record({ change: 7, mark: true }),
        ];
        const cards = changeCards([a, b, c]);
        expect(cards.map((card) => card.records)).toEqual([[a, c], [b]]);
        expect(cards.map((card) => card.first)).toEqual([a, b]);
        /* An engine that does not group: one card per record. */
        expect(changeCards([record({}), record({})])).toHaveLength(2);
        expect(changeCards([])).toEqual([]);
    });

    it('says the text of a change on one line', () => {
        expect(said({ text: 'hello world' })).toEqual(['Inserted | hello world']);
        const typed = [{ text: 'new' }, { mark: true }, { text: 'lines ' }];
        expect(said(...typed)).toEqual(['Inserted | new lines']);
        expect(said({ mark: true }, { text: 'behind an Enter' })).toEqual([
            'Inserted | behind an Enter',
        ]);
        expect(said({ mark: true })).toEqual(['Paragraph split | ']);
        expect(said({ kind: 'delete', mark: true })).toEqual(['Paragraphs merged | ']);
        const [card] = changeCards([record({ text: 'نص عربي مضاف' })]);
        expect(card).toMatchObject({ words: 'نص عربي مضاف', quoted: true });
    });

    it('says what was replaced with what', () => {
        const [old, now] = [{ kind: 'delete', text: 'old words' } as const, { text: 'new words' }];
        expect(said(old, now)).toEqual(['Replaced | old words | new words']);
        /* After a Backspace the new text stands in front. */
        expect(said(now, old)).toEqual(['Replaced | old words | new words']);
        expect(said(old, {})).toEqual(['Replaced | old words | Hidden text']);
        const picture: Partial<RevisionSnapshot> = { kind: 'delete', holds: ['picture'] };
        expect(said(picture, now)).toEqual(['Replaced | Picture | new words']);
    });

    it('has one colour for a replacement, whichever half stands first', () => {
        const [old, now] = [record({ kind: 'delete', change: 1 }), record({ change: 1 })];
        const tones = [[old, now], [now, old], [now], [old]].map((r) => changeCards(r).map(cardTone));
        expect(tones).toEqual([['replace'], ['replace'], ['insert'], ['delete']]);
    });

    it('names what is no text', () => {
        expect(said({ text: ' ', holds: ['space'] })).toEqual(['Inserted | Space']);
        expect(said({ holds: ['page-break', 'picture'] })).toEqual([
            'Inserted | Picture, Page break',
        ]);
    });

    it('says a table row by its cells, and counts several', () => {
        const row = (n: number, extra: Partial<RevisionSnapshot> = {}) =>
            ({ kind: 'delete', row: n, depth: 1, text: `cells of ${n}`, ...extra }) as const;
        const inside = { kind: 'delete', depth: 1 } as const;
        expect(said(row(1), inside)).toEqual(['Table row deleted | cells of 1']);
        const nested = row(0, { depth: 2, text: '' });
        expect(said(row(1), nested, inside, row(2))).toEqual([
            '2 table rows deleted | cells of 1 cells of 2',
        ]);
        /* What was typed behind the table is part of it. */
        const table = [{ row: 0, depth: 1, text: 'cell' }, { text: 'after' }];
        expect(said(...table)).toEqual(['Inserted | cell after']);
    });

    it('lists formatting once and in one order', () => {
        const format = { kind: 'format' } as const;
        expect(
            said({ ...format, look: ['font-size', 'not-bold'] }, { ...format, look: ['font-size'] }),
        ).toEqual(['Formatted | Not bold, Font size']);
        const paragraph = { ...format, para_props: true, look: ['spacing', 'centered'] } as const;
        expect(said({ ...paragraph, look: [...paragraph.look] })).toEqual([
            'Paragraph formatted | Centered, Spacing',
        ]);
        expect(said({ ...format, formatted: 'section' })).toEqual(['Section formatted | ']);
    });

    it('cuts a long text at 300 characters, between two of them', () => {
        const [card] = changeCards([record({ text: '😀'.repeat(301) })]);
        expect(card?.words).toBe(`${'😀'.repeat(300)}…`);
        const [whole] = changeCards([record({ text: 'a'.repeat(300) })]);
        expect(whole?.words).toBe('a'.repeat(300));
    });
});
