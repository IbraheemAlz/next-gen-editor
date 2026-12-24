/** Issue #921 — what the Sort dialog offers and sends. */
import { describe, expect, it } from 'vitest';
import type { TablePropertiesReport } from '@nge/core';
import {
    firstLines,
    NO_KEY,
    paragraphKeys,
    rowKeys,
    separatorOf,
    sortChoices,
    startsWithHeading,
    WHOLE_PARAGRAPH,
    withinChoices,
    type SortTarget,
} from './sortForm';

const text = (more = {}): SortTarget => ({
    of: 'paragraphs',
    fields: { paragraphs: 3, tabs: 2, commas: 1, ...more },
});
const rows = (more: Partial<TablePropertiesReport> = {}): SortTarget => ({
    of: 'rows',
    table: { from_col: 1, column_count: 3, header_rows: 0, draws_heading_row: false, ...more } as
        TablePropertiesReport,
});

describe('the Sort dialog', () => {
    it('starts with all of the paragraph, or the column the caret is in', () => {
        expect(firstLines(text()).map((l) => l.by)).toEqual([WHOLE_PARAGRAPH, NO_KEY, NO_KEY]);
        expect(firstLines(rows()).map((l) => l.by)).toEqual([1, NO_KEY, NO_KEY]);
    });

    it('offers as many fields as the separator makes', () => {
        const names = (t: SortTarget, by: 'TAB' | 'COMMA' | 'OTHER') =>
            sortChoices(t, by).map((c) => c.name);
        expect(names(text(), 'TAB')).toEqual(['Paragraphs', 'Field 1', 'Field 2']);
        expect(names(text(), 'COMMA')).toEqual(['Paragraphs', 'Field 1']);
        expect(names(text(), 'OTHER')).toEqual(['Paragraphs', 'Field 1']);
        expect(names(text({ other: 3 }), 'OTHER')).toHaveLength(4);
        expect(names(rows(), 'TAB')).toEqual(['Column 1', 'Column 2', 'Column 3']);
    });

    it('drops a field another separator does not make', () => {
        const lines = firstLines(text()).map((l, i) => ({ ...l, by: [1, 1, 0][i] ?? NO_KEY }));
        const kept = withinChoices(lines, sortChoices(text(), 'COMMA'));
        expect(kept.map((l) => l.by)).toEqual([WHOLE_PARAGRAPH, NO_KEY, 0]);
    });

    it('knows a heading from the table, not from its style’s name', () => {
        expect(startsWithHeading(rows({ style_id: 'Tabellenraster' }))).toBe(false);
        expect(startsWithHeading(rows({ draws_heading_row: true }))).toBe(true);
        expect(startsWithHeading(rows({ header_rows: 1 }))).toBe(true);
        expect(startsWithHeading(text())).toBe(false);
    });

    it('sends the lines that name something', () => {
        const lines = firstLines(text());
        expect(paragraphKeys(lines)).toEqual([{ kind: 'Text', descending: false }]);
        const second = { by: 0, kind: 'Number' as const, descending: true };
        expect(paragraphKeys([...lines.slice(0, 1), second])[1]).toEqual({
            field: 0,
            kind: 'Number',
            descending: true,
        });
        expect(rowKeys([second, ...lines.slice(1)])).toEqual([
            { column: 0, kind: 'Number', descending: true },
        ]);
    });

    it('takes one character as the separator', () => {
        expect(separatorOf('TAB', '')).toEqual({ kind: 'TAB' });
        expect(separatorOf('OTHER', '')).toBeUndefined();
        expect(separatorOf('OTHER', '؛ x')).toEqual({ kind: 'OTHER', character: '؛' });
    });
});
