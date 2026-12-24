/**
 * Where a comment stands.
 *
 * Issue #264 — a file can bring comments into a header, a footer, a note or a
 * text box: their places are places of that story, not of the body. Issue
 * #692 — a comment whose text was deleted stays, as in Word, and says so.
 */
import type {
    BlockPath,
    BridgeStoryRef,
    CommentSnapshot,
    LogicalPos,
    LogicalRange,
} from '@nge/core';
import { comparePos } from './commentConnector';
import { t } from './language';
import { storyLabel } from './revisionLocation';

/** Issue #254 — the anchored range of a row: its full paths when the
 *  engine reports them, else the flat index read as a top-level block
 *  (implementations that pre-date the paths). */
export function anchorOf(c: CommentSnapshot): LogicalRange {
    const pos = (path: BlockPath | undefined, block: number, offset: number): LogicalPos => ({
        path: path ?? { steps: [{ kind: 'BLOCK', idx: block }] },
        offset,
    });
    return {
        start: pos(c.start_path, c.start_block, c.start_offset),
        end: pos(c.end_path, c.end_block, c.end_offset),
    };
}

/** Whether `c` stands in `story`, the one that is open (`undefined`: the
 *  body), so that a caret there can be in its text. */
export function standsIn(
    c: CommentSnapshot,
    story: Pick<BridgeStoryRef, 'area' | 'rid'> | undefined,
): boolean {
    return c.story?.area === story?.area && c.story?.rid === story?.rid;
}

/** The order of the column: the comments of the body as their text comes, then
 *  the others as the engine lists them, story by story. */
export function compareComments(a: CommentSnapshot, b: CommentSnapshot): number {
    if (a.story || b.story) return Number(b.story === undefined) - Number(a.story === undefined);
    return comparePos(anchorOf(a).start, anchorOf(b).start) || a.id - b.id;
}

/** What a card says about its place: nothing when it is on text of the body. */
export function placeNote(c: CommentSnapshot): string | undefined {
    if (c.parent_id != null) return undefined;
    const { start, end } = anchorOf(c);
    const nowhere = comparePos(start, end) === 0;
    return storyLabel(c) ?? (nowhere ? t('This comment is not on any text.') : undefined);
}
