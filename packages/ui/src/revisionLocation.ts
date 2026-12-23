import type { RevisionSnapshot } from '@nge/core';

/** Issue #440 — where a review-pane row's change sits: the top-level
 *  block, the table nesting depth when it is inside a table cell (or is a
 *  row change), then the row or the byte range. */
export function locationLabel(rev: RevisionSnapshot): string {
    const parts = [`block ${rev.block}`];
    const depth = rev.depth ?? 0;
    if (depth > 0) {
        parts.push(depth === 1 ? 'table' : `table depth ${depth}`);
    }
    parts.push(rev.row !== undefined ? `row ${rev.row + 1}` : `${rev.start}–${rev.end}`);
    return parts.join(' · ');
}

/** Issue #247 — the row label of a revision kind (issue #262: a
 *  paragraph-mark revision reads as a paragraph split / merge, issue
 *  #372: a mark formatting change as a formatted mark; issue #365: a
 *  table-row revision as a row insertion / deletion; issue #382: a
 *  paragraph-property change as a formatted paragraph). */
export function kindLabel(rev: RevisionSnapshot): string {
    if (rev.para_props) {
        return 'Paragraph formatted';
    }
    if (rev.row !== undefined) {
        return rev.kind === 'delete' || rev.kind === 'move-from'
            ? 'Table row deleted'
            : 'Table row inserted';
    }
    if (rev.mark) {
        switch (rev.kind) {
            case 'insert':
            case 'move-to':
                return 'Paragraph split';
            /* Issue #372 — the mark's own formatting change. */
            case 'format':
                return 'Paragraph mark formatted';
            default:
                return 'Paragraphs merged';
        }
    }
    switch (rev.kind) {
        case 'insert':
            return 'Inserted';
        case 'delete':
            return 'Deleted';
        case 'format':
            return 'Formatted';
        case 'move-from':
            return 'Moved from';
        case 'move-to':
            return 'Moved to';
    }
}
