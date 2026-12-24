import type { RevisionSnapshot, RevisionStory } from '@nge/core';

/** Issue #440 — where a review-pane row's change sits: the top-level
 *  block, the table nesting depth when it is inside a table cell (or is a
 *  row change), then the row or the byte range. Issue #967 — a section's
 *  change is about all of it: the row says where the section ends. */
export function locationLabel(rev: RevisionSnapshot): string {
    if (rev.formatted === 'section') return `up to block ${rev.block}`;
    const parts = [`block ${rev.block}`];
    const depth = rev.depth ?? 0;
    if (depth > 0) {
        parts.push(depth === 1 ? 'table' : `table depth ${depth}`);
    }
    if (rev.row !== undefined) parts.push(`row ${rev.row + 1}`);
    /* Issue #660 — a whole table has no bytes. */
    else if (rev.formatted === undefined) parts.push(`${rev.start}–${rev.end}`);
    return parts.join(' · ');
}

const STORY_LABELS: Readonly<Record<RevisionStory['area'], string>> = {
    Header: 'Header',
    Footer: 'Footer',
    Footnote: 'Footnote',
    Endnote: 'Endnote',
    TextBox: 'Text box',
};

/** Issue #368 — the badge of a change (issue #264: or a comment) outside the
 *  body: the story it is in, a note with its printed mark. `undefined` for the
 *  body. */
export function storyLabel(rev: { story?: RevisionStory }): string | undefined {
    if (rev.story === undefined) return undefined;
    const name = STORY_LABELS[rev.story.area];
    return rev.story.marker === undefined ? name : `${name} ${rev.story.marker}`;
}

/** Issue #247 — the row label of a revision kind (issue #262: a
 *  paragraph-mark revision reads as a paragraph split / merge, issue
 *  #372: a mark formatting change as a formatted mark; issue #365: a
 *  table-row revision as a row insertion / deletion; issue #382: a
 *  paragraph-property change as a formatted paragraph; issue #967: a
 *  section-property change as a formatted section; issue #660: a table's, a
 *  row's or a cell's as a formatted table). */
export function kindLabel(rev: RevisionSnapshot): string {
    if (rev.formatted === 'section') return 'Section formatted';
    if (rev.formatted === 'table') return 'Table formatted';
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
