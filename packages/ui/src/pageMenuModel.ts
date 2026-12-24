/**
 * pageMenuModel — what the menu of the page offers at a place, and in which
 * order (issue #1185): the clipboard, the text, then whatever stands there. A
 * row about something that is not there is left out; one that cannot do
 * anything here is grey and says why, which its component decides.
 */
import type { HeaderFooterArea } from '@nge/core';

export type PageMenuRow =
    | 'cut'
    | 'copy'
    | 'paste'
    | 'paste-text'
    | 'font'
    | 'link'
    | 'comment'
    | 'open-link'
    | 'edit-link'
    | 'remove-link'
    | 'copy-address'
    | 'change-picture'
    | 'wrap'
    | 'alt-text'
    | 'size'
    | 'crop'
    | 'accept'
    | 'reject'
    | 'restart-list'
    | 'continue-list'
    | 'update-fields'
    | 'field-codes'
    | 'update-contents'
    | 'go-to-note'
    | 'convert-note'
    | 'edit-band'
    | 'close-story'
    | 'table';

export interface PagePlace {
    /** The selected object: a picture with a file, one without (a shape, a
     *  chart), Word's horizontal line. */
    readonly object?: 'picture' | 'drawing' | 'line' | undefined;
    /** Another picture file can take its place (issue #1237): a picture, or
     *  the frame of one that is only linked. */
    readonly replace?: boolean | undefined;
    /** A cross-reference is a field that jumps: its address is nobody's. */
    readonly link?: 'link' | 'reference' | undefined;
    /** There is a tracked change to decide about. */
    readonly change?: boolean | undefined;
    /** A numbered item; a bullet has nothing to restart. */
    readonly numbered?: boolean | undefined;
    readonly field?: 'contents' | 'other' | undefined;
    /** The reference of a note stands there. */
    readonly note?: 'Footnote' | 'Endnote' | undefined;
    /** The part that is being edited instead of the text. */
    readonly story?: HeaderFooterArea | undefined;
    /** The margin band under the pointer. */
    readonly band?: 'Header' | 'Footer' | undefined;
    readonly table?: boolean | undefined;
}

const OBJECT: Record<NonNullable<PagePlace['object']>, readonly PageMenuRow[]> = {
    picture: ['wrap', 'alt-text', 'size', 'crop'],
    drawing: ['wrap', 'alt-text', 'size'],
    line: ['size'],
};

/** The kind of the note at `at`: of the reference there, or the open one. */
export const noteKind = (at: PagePlace): PagePlace['note'] =>
    at.story === 'Footnote' || at.story === 'Endnote' ? at.story : at.note;

/** The rows at `at`, in groups with a line between them. */
export function pageMenu(at: PagePlace): readonly (readonly PageMenuRow[])[] {
    const { object } = at;
    const text = object === undefined;
    const groups: (readonly PageMenuRow[] | false | undefined)[] = [
        ['cut', 'copy', 'paste', 'paste-text'],
        [
            ...(text ? (['font'] as const) : []),
            ...(at.link || object === 'line' ? [] : (['link'] as const)),
            'comment',
        ],
        at.link === 'link' && ['open-link', 'edit-link', 'remove-link', 'copy-address'],
        at.link === 'reference' && ['open-link'],
        object && [...(at.replace ? (['change-picture'] as const) : []), ...OBJECT[object]],
        text && at.story === 'TextBox' && OBJECT.drawing,
        at.change && ['accept', 'reject'],
        text && at.numbered && ['restart-list', 'continue-list'],
        text && at.field === 'other' && ['update-fields', 'field-codes'],
        text && at.field === 'contents' && ['update-contents'],
        text && at.note && ['go-to-note', 'convert-note'],
        [
            ...(at.band !== undefined && at.band !== at.story ? (['edit-band'] as const) : []),
            ...(text && at.story && noteKind(at) ? (['convert-note'] as const) : []),
            ...(at.story ? (['close-story'] as const) : []),
        ],
        text && at.table && ['table'],
    ];
    return groups.filter((g) => g !== undefined && g !== false && g.length > 0) as PageMenuRow[][];
}
