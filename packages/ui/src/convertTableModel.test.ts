/** Issue #920 — what the conversion dialogs propose. */
import { describe, expect, it } from 'vitest';
import { columnsFor, firstSeparator, rowsFor } from './convertTableModel';

const text = { paragraphs: 5, tabs: 3, commas: 2 };

describe('Convert Text to Table', () => {
    it('reads the separator off the text: tabs, commas, paragraphs', () => {
        expect(firstSeparator(text)).toBe('TAB');
        expect(firstSeparator({ ...text, tabs: 1 })).toBe('COMMA');
        expect(firstSeparator({ ...text, tabs: 1, commas: 1 })).toBe('PARAGRAPH');
    });

    it('proposes a column for every field, never more than a table can have', () => {
        expect(columnsFor(text, 'TAB')).toBe(3);
        expect(columnsFor(text, 'COMMA')).toBe(2);
        expect(columnsFor(text, 'PARAGRAPH')).toBe(1);
        expect(columnsFor(text, 'OTHER')).toBe(1);
        expect(columnsFor({ ...text, other: 200 }, 'OTHER')).toBe(63);
    });

    it('says the rows, or that only the text knows them', () => {
        expect(rowsFor(text, 'TAB', 3)).toBe(5);
        expect(rowsFor(text, 'TAB', 4)).toBe(5);
        expect(rowsFor(text, 'TAB', 2)).toBeUndefined();
        expect(rowsFor({ ...text, paragraphs: 1 }, 'TAB', 2)).toBe(2);
        expect(rowsFor(text, 'PARAGRAPH', 1)).toBe(5);
        expect(rowsFor(text, 'PARAGRAPH', 2)).toBe(3);
    });
});
