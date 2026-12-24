import { describe, expect, it } from 'vitest';
import type { RevisionSnapshot } from '@nge/core';
import { kindLabel, locationLabel, storyLabel } from './revisionLocation';

const rev = (extra: Partial<RevisionSnapshot>): RevisionSnapshot => ({
    block: 2,
    start: 3,
    end: 7,
    kind: 'insert',
    author: 'Bob',
    date: '',
    ...extra,
});

describe('locationLabel (issue #440)', () => {
    it('reads a body revision as block + range', () => {
        expect(locationLabel(rev({}))).toBe('block 2 · 3–7');
    });

    it('marks a change inside a top-level table', () => {
        expect(locationLabel(rev({ depth: 1 }))).toBe('block 2 · table · 3–7');
        expect(locationLabel(rev({ depth: 1, row: 0, start: 0, end: 0 }))).toBe(
            'block 2 · table · row 1',
        );
    });

    it('names the nesting depth of a change in a nested table', () => {
        expect(locationLabel(rev({ depth: 3 }))).toBe('block 2 · table depth 3 · 3–7');
        expect(locationLabel(rev({ depth: 2, row: 1 }))).toBe('block 2 · table depth 2 · row 2');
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
        expect(locationLabel(table)).toBe('block 2 · table');
        expect(kindLabel({ ...table, row: 1 })).toBe('Table formatted');
        expect(locationLabel({ ...table, row: 1 })).toBe('block 2 · table · row 2');
    });

    it('reads a section-property change as a formatted section (issue #967)', () => {
        const section = rev({ kind: 'format', formatted: 'section', start: 9, end: 9 });
        expect(kindLabel(section)).toBe('Section formatted');
        expect(locationLabel(section)).toBe('up to block 2');
    });
});
