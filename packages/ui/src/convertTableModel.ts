/**
 * convertTableModel — what the two dialogs of issue #920 (text made a table, a
 * table made text) start with and say, without their DOM.
 */
import type { TextFieldsReport } from '@nge/core';
import { fieldCount, type SeparatorKind } from './sortForm';
import { LIMITS } from './tableSizeModel';

/** The tabs of the text, else its commas, else its paragraphs. */
export function firstSeparator(fields: TextFieldsReport): SeparatorKind {
    if (fields.tabs > 1) return 'TAB';
    return fields.commas > 1 ? 'COMMA' : 'PARAGRAPH';
}

/** The columns every field of a line finds room in. */
export function columnsFor(fields: TextFieldsReport, kind: SeparatorKind): number {
    return Math.min(Math.max(fieldCount(fields, kind), 1), LIMITS.cols);
}

/** The rows there will be; `undefined` when only the text can say: of several
 *  lines some have more fields than there are columns, and go on below. */
export function rowsFor(
    fields: TextFieldsReport,
    kind: SeparatorKind,
    columns: number,
): number | undefined {
    if (kind === 'PARAGRAPH') return Math.ceil(fields.paragraphs / columns);
    const most = fieldCount(fields, kind);
    if (most <= columns) return fields.paragraphs;
    return fields.paragraphs === 1 ? Math.ceil(most / columns) : undefined;
}
