import { describe, expect, it } from 'vitest';
import type { NoteNumbering } from '@nge/core';
import { ARABIC_DIGITS } from './listFormats';
import {
    NO_NOTES,
    noteConversions,
    noteCounts,
    noteFormats,
    noteNumbering,
    noteOptionsDraft,
    noteRestarts,
    withRestart,
} from './noteOptionsModel';

const own: NoteNumbering = { format: 'upperRoman', start_at: 4, restart: 'EachSection' };

describe('the options of footnotes and endnotes (#1339)', () => {
    it('open on what the section has, else on Word’s', () => {
        const usual = { start: '1', restart: 'Continuous' };
        expect(noteOptionsDraft(undefined, 'Footnotes')).toEqual({
            notes: 'Footnotes',
            format: 'decimal',
            ...usual,
        });
        const g = { footnote_numbering: own };
        expect(noteOptionsDraft(g, 'Endnotes')).toEqual({
            notes: 'Endnotes',
            format: 'lowerRoman',
            ...usual,
        });
        expect(noteOptionsDraft(g, 'Footnotes')).toEqual({
            notes: 'Footnotes',
            format: 'upperRoman',
            start: '4',
            restart: 'EachSection',
        });
    });

    it('send back unchanged what they opened on', () => {
        const others: NoteNumbering[] = [
            own,
            { format: 'thaiNumbers', start_at: 1, restart: 'EachPage' },
            { format: 'custom', pattern: '001, 002, ...', start_at: 2, restart: 'Continuous' },
            { format: 'custom', pattern: ARABIC_DIGITS, start_at: 1, restart: 'Continuous' },
        ];
        for (const numbering of others) {
            const g = { footnote_numbering: numbering };
            const draft = noteOptionsDraft(g, 'Footnotes');
            const ids = noteFormats(g, 'Footnotes', false).map((f) => f.id);
            expect(ids.filter((id) => id === draft.format)).toHaveLength(1);
            expect(noteNumbering(draft, g)).toEqual({ numbering });
        }
    });

    it('offer Arabic digits, first beside Arabic text', () => {
        const ids = (rtl: boolean) => noteFormats(undefined, 'Footnotes', rtl).map((f) => f.id);
        expect(ids(true).slice(0, 3)).toEqual([ARABIC_DIGITS, 'arabicAlpha', 'arabicAbjad']);
        expect(ids(false)[0]).toBe('decimal');
        expect([...ids(false)].sort()).toEqual([...ids(true)].sort());
        expect(noteNumbering({ ...noteOptionsDraft(undefined, 'Endnotes'), format: ARABIC_DIGITS }, undefined))
            .toEqual({
                numbering: {
                    format: 'custom',
                    pattern: ARABIC_DIGITS,
                    start_at: 1,
                    restart: 'Continuous',
                },
            });
    });

    it('count on every page in footnotes only', () => {
        const ids = (notes: 'Footnotes' | 'Endnotes') => noteRestarts(notes).map((r) => r.id);
        expect(ids('Footnotes')).toEqual(['Continuous', 'EachPage', 'EachSection']);
        expect(ids('Endnotes')).toEqual(['Continuous', 'EachSection']);
        const each: NoteNumbering = { format: 'decimal', start_at: 1, restart: 'EachPage' };
        expect(noteOptionsDraft({ endnote_numbering: each }, 'Endnotes').restart).toBe('Continuous');
    });

    it('begin a count anew with 1, or as the section does', () => {
        const g = { footnote_numbering: own };
        const typed = { ...noteOptionsDraft(g, 'Footnotes'), start: '7' };
        expect(withRestart(typed, 'EachPage', g).start).toBe('1');
        expect(withRestart(typed, 'EachSection', g).start).toBe('4');
    });

    it('read the first number, in Arabic digits too', () => {
        const start = (start: string) =>
            noteNumbering({ ...noteOptionsDraft(undefined, 'Footnotes'), start }, undefined);
        expect(start('٣٢')).toHaveProperty('numbering.start_at', 32);
        expect(start('16383')).toHaveProperty('numbering.start_at', 16_383);
        for (const none of ['', '0', '1.5', '16384', 'iv']) {
            expect(start(none), none).toHaveProperty('refusal');
        }
    });
});

describe('the three ways to convert all notes (#1340)', () => {
    const possible = (kinds: ('Footnote' | 'Endnote' | 'Caption' | 'Heading')[]) =>
        noteConversions(noteCounts(kinds.map((kind) => ({ kind }))))
            .filter((way) => way.possible)
            .map((way) => way.id);

    it('are open where there are notes to do it with', () => {
        expect(possible(['Heading', 'Footnote', 'Caption'])).toEqual(['Footnotes']);
        expect(possible(['Endnote', 'Endnote'])).toEqual(['Endnotes']);
        expect(possible(['Endnote', 'Footnote'])).toEqual(['Footnotes', 'Endnotes', 'All']);
        expect(possible(['Heading'])).toEqual([]);
        expect(noteConversions(NO_NOTES)).toHaveLength(3);
    });
});
