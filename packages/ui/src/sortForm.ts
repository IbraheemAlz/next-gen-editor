/**
 * sortForm — what the Sort dialog shows and sends, without its DOM: Word's
 * one dialog for the rows of a table (issue #864) and for the selected
 * paragraphs (issue #921).
 */
import type {
    ParagraphSortKey,
    TablePropertiesReport,
    TableSortKey,
    TableSortKind,
    TextFieldsReport,
    TextSeparator,
} from '@nge/core';
import { t } from './language';

export type SortTarget =
    | { of: 'rows'; table: TablePropertiesReport }
    | { of: 'paragraphs'; fields: TextFieldsReport };

/** What stands between the fields of a line, as a dialog's list has it. */
export type SeparatorKind = TextSeparator['kind'];

/** "Sort by" / "Then by": `by` is one of [`sortChoices`]. */
export interface SortLine {
    by: number;
    kind: TableSortKind;
    descending: boolean;
}

/** No column, no field: the line does not count. */
export const NO_KEY = -1;
/** The whole paragraph. Fields and columns are counted from 0. */
export const WHOLE_PARAGRAPH = -2;

/** The lines of the dialog, and the names of the three boxes of each. */
export const SORT_LINES = [
    {
        label: 'Sort by',
        column: 'Sort by column',
        field: 'Sort by field',
        kind: 'Sort by type',
        order: 'Sort by order',
    },
    {
        label: 'Then by',
        column: 'Then by column',
        field: 'Then by field',
        kind: 'Then by type',
        order: 'Then by order',
    },
    {
        label: 'Then by',
        column: 'Then by column 2',
        field: 'Then by field 2',
        kind: 'Then by type 2',
        order: 'Then by order 2',
    },
] as const;

export function firstLines(target: SortTarget): SortLine[] {
    const first = target.of === 'rows' ? target.table.from_col : WHOLE_PARAGRAPH;
    return SORT_LINES.map((_, i) => ({
        by: i === 0 ? first : NO_KEY,
        kind: 'Text',
        descending: false,
    }));
}

/** A first row that repeats, or that the table's style draws as a heading, is
 *  one. Nothing says that of a paragraph. */
export function startsWithHeading(target: SortTarget): boolean {
    return target.of === 'rows' && (target.table.header_rows > 0 || target.table.draws_heading_row === true);
}

/** The character of a separator; `other` is what the box holds. */
export function separatorOf(kind: SeparatorKind, other: string): TextSeparator | undefined {
    if (kind !== 'OTHER') return { kind };
    const character = [...other][0];
    return character === undefined ? undefined : { kind, character };
}

/** How many fields the paragraphs have with this separator. */
export function fieldCount(fields: TextFieldsReport, kind: SeparatorKind): number {
    if (kind === 'PARAGRAPH') return 1;
    if (kind === 'TAB') return fields.tabs;
    return kind === 'COMMA' ? fields.commas : (fields.other ?? 1);
}

/** What a line can sort by. */
export function sortChoices(
    target: SortTarget,
    separator: SeparatorKind,
): { by: number; name: string }[] {
    const named = (name: string, count: number) =>
        Array.from({ length: count }, (_, by) => ({ by, name: t(name, { n: by + 1 }) }));
    if (target.of === 'rows') return named('Column {n}', target.table.column_count);
    return [
        { by: WHOLE_PARAGRAPH, name: t('Paragraphs') },
        ...named('Field {n}', fieldCount(target.fields, separator)),
    ];
}

/** `lines` with those that name a field there is none of any more put back. */
export function withinChoices(lines: SortLine[], choices: { by: number }[]): SortLine[] {
    const known = new Set(choices.map((c) => c.by));
    return lines.map((line, i) =>
        line.by === NO_KEY || known.has(line.by)
            ? line
            : { ...line, by: i === 0 ? (choices[0]?.by ?? NO_KEY) : NO_KEY },
    );
}

export function rowKeys(lines: SortLine[]): TableSortKey[] {
    return lines
        .filter((l) => l.by !== NO_KEY)
        .map(({ by, kind, descending }) => ({ column: by, kind, descending }));
}

export function paragraphKeys(lines: SortLine[]): ParagraphSortKey[] {
    return lines
        .filter((l) => l.by !== NO_KEY)
        .map(({ by, kind, descending }) => ({
            ...(by === WHOLE_PARAGRAPH ? {} : { field: by }),
            kind,
            descending,
        }));
}
