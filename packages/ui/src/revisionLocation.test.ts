import { afterEach, describe, expect, it } from 'vitest';
import { setInterfaceLanguage, type RevisionSnapshot } from '@nge/core';
import { kindLabel, placeLabel, storyLabel } from './revisionLocation';

const rev = (extra: Partial<RevisionSnapshot>): RevisionSnapshot => ({
    block: 2,
    start: 3,
    end: 7,
    kind: 'insert',
    author: 'Bob',
    date: '',
    ...extra,
});

describe('placeLabel (issue #1206)', () => {
    afterEach(() => setInterfaceLanguage('en'));

    const block = (idx: number) => ({ kind: 'BLOCK', idx }) as const;
    const cell = (row: number) => ({ kind: 'CELL', row, col: 0 }) as const;

    it('is the page, or nothing while nobody knows it', () => {
        expect(placeLabel(rev({ page: 4 }))).toBe('Page 4');
        expect(placeLabel(rev({}))).toBeUndefined();
        expect(placeLabel(rev({ row: 1, depth: 1 }))).toBeUndefined();
    });

    it('has the row of a change in a table', () => {
        const steps = [block(2), cell(4), block(0)];
        const text = rev({ page: 4, depth: 1, path: { steps } });
        expect(placeLabel(text)).toBe('Page 4, table row 5');
        const nested = { steps: [...steps, cell(0), block(0)] };
        expect(placeLabel({ ...text, depth: 2, path: nested })).toBe('Page 4, table row 1');
        /* A row that came or went: its path is the table's. */
        const row = rev({ page: 4, depth: 1, row: 1, path: { steps: [block(2)] } });
        expect(placeLabel(row)).toBe('Page 4, table row 2');
        expect(placeLabel({ ...row, path: { steps } })).toBe('Page 4, table row 2');
    });

    it('is said in Arabic', () => {
        setInterfaceLanguage('ar');
        expect(placeLabel(rev({ page: 4 }))).toBe('الصفحة 4');
        expect(placeLabel(rev({ page: 4, row: 1 }))).toBe('الصفحة 4، الصف 2 من الجدول');
    });
});

describe('storyLabel (issue #368)', () => {
    it('is absent for the body and names every other story', () => {
        expect(storyLabel(rev({}))).toBeUndefined();
        expect(storyLabel(rev({ story: { area: 'Header', rid: 'rId7' } }))).toBe('Header');
        expect(storyLabel(rev({ story: { area: 'TextBox', rid: '0@3' } }))).toBe('Text box');
    });

    it('names a note by its printed mark', () => {
        expect(storyLabel(rev({ story: { area: 'Footnote', rid: '2', marker: '1' } }))).toBe(
            'Footnote 1',
        );
        expect(storyLabel(rev({ story: { area: 'Endnote', rid: '3' } }))).toBe('Endnote');
    });
});

describe('kindLabel', () => {
    it('names text, mark and row changes', () => {
        expect(kindLabel(rev({}))).toBe('Inserted');
        expect(kindLabel(rev({ kind: 'format' }))).toBe('Formatted');
        expect(kindLabel(rev({ mark: true }))).toBe('Paragraph split');
        expect(kindLabel(rev({ kind: 'delete', row: 0 }))).toBe('Table row deleted');
    });

    it('reads a mark formatting change as a formatted mark (issue #372)', () => {
        expect(kindLabel(rev({ kind: 'format', mark: true, start: 9, end: 9 }))).toBe(
            'Paragraph mark formatted',
        );
        expect(kindLabel(rev({ kind: 'delete', mark: true }))).toBe('Paragraphs merged');
    });

    it('reads a paragraph-property change as a formatted paragraph (issue #382)', () => {
        expect(kindLabel(rev({ kind: 'format', para_props: true, start: 0, end: 9 }))).toBe(
            'Paragraph formatted',
        );
    });

    it('reads a change of a table, a row or a cell as a formatted table (issue #660)', () => {
        const table = rev({ kind: 'format', formatted: 'table', depth: 1, start: 0, end: 0 });
        expect(kindLabel(table)).toBe('Table formatted');
        expect(kindLabel({ ...table, row: 1 })).toBe('Table formatted');
    });

    it('reads a section-property change as a formatted section (issue #967)', () => {
        const section = rev({ kind: 'format', formatted: 'section', start: 9, end: 9 });
        expect(kindLabel(section)).toBe('Section formatted');
    });
});
