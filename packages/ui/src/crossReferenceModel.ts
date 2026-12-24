/**
 * crossReferenceModel — the decisions of the Cross-reference dialog (issue
 * #866): the types to refer to, what each type offers to repeat, and the
 * document's targets of a type.
 */
import type { OutlineBookmark, LogicalPos, ReferenceContent, ReferenceTarget } from '@nge/core';
import { sameLabel } from './captionModel';
import { t } from './language';

/** A kind of target; a caption's is its label. */
export interface ReferenceType {
    readonly id: string;
    readonly shown: string;
}

export interface Choice {
    readonly shown: string;
    readonly to: { bookmark: string } | { at: LogicalPos };
}

const CAPTION = 'Caption:';

const TYPES: readonly ReferenceType[] = [
    { id: 'NumberedItem', shown: 'Numbered item' },
    { id: 'Heading', shown: 'Heading' },
    { id: 'Bookmark', shown: 'Bookmark' },
    { id: 'Footnote', shown: 'Footnote' },
    { id: 'Endnote', shown: 'Endnote' },
    ...['Figure', 'Table', 'Equation'].map((l) => ({ id: CAPTION + l, shown: l })),
];

/** What the list calls a type; a caption's label is a word of the document. */
export const typeName = ({ id, shown }: ReferenceType): string =>
    id.startsWith(CAPTION) ? shown : t(shown);

/** Word's types, then the labels only this document uses. */
export function referenceTypes(targets: readonly ReferenceTarget[]): ReferenceType[] {
    const all = [...TYPES];
    for (const { label } of targets) {
        if (label === undefined) continue;
        if (!all.some((t) => t.id.startsWith(CAPTION) && sameLabel(t.shown, label)))
            all.push({ id: CAPTION + label, shown: label });
    }
    return all;
}

/** The targets of a type, in document order; a heading's or an item's level
 *  shows as its indent. */
export function choices(
    type: string,
    targets: readonly ReferenceTarget[],
    bookmarks: readonly OutlineBookmark[],
): Choice[] {
    if (type === 'Bookmark')
        return bookmarks
            .filter((b) => !b.hidden)
            .map((b) => ({ shown: b.name, to: { bookmark: b.name } }));
    const label = type.startsWith(CAPTION) ? type.slice(CAPTION.length) : undefined;
    return targets
        .filter((t) =>
            label === undefined
                ? t.kind === type
                : t.label !== undefined && sameLabel(t.label, label),
        )
        .map((t) => ({
            /* No-break spaces: an option's leading white space is dropped. */
            shown: '\u00a0'.repeat(3 * (t.level - 1)) + t.text,
            to: { at: t.at },
        }));
}

type Offer = readonly { readonly content: ReferenceContent; readonly shown: string }[];

const page = { content: 'Page', shown: 'Page number' } as const;
const position = { content: 'Position', shown: 'Above/below' } as const;
const paragraphNumbers = [
    { content: 'Number', shown: 'Paragraph number' },
    { content: 'NumberAlone', shown: 'Paragraph number (no context)' },
    { content: 'FullNumber', shown: 'Paragraph number (full context)' },
] as const;
const headingNumbers = [
    { content: 'Number', shown: 'Heading number' },
    { content: 'NumberAlone', shown: 'Heading number (no context)' },
    { content: 'FullNumber', shown: 'Heading number (full context)' },
] as const;

/** What a reference to a type can repeat, in Word's words. */
export function contents(type: string): Offer {
    switch (type) {
        case 'NumberedItem':
            return [
                ...paragraphNumbers,
                { content: 'Text', shown: 'Paragraph text' },
                page,
                position,
            ];
        case 'Heading':
            return [
                { content: 'Text', shown: 'Heading text' },
                page,
                ...headingNumbers,
                position,
            ];
        case 'Bookmark':
            return [
                { content: 'Text', shown: 'Bookmark text' },
                page,
                ...paragraphNumbers,
                position,
            ];
        case 'Footnote':
            return [
                { content: 'NoteNumber', shown: 'Footnote number' },
                page,
                position,
                { content: 'NoteMark', shown: 'Footnote number (formatted)' },
            ];
        case 'Endnote':
            return [
                { content: 'NoteNumber', shown: 'Endnote number' },
                page,
                position,
                { content: 'NoteMark', shown: 'Endnote number (formatted)' },
            ];
        default:
            return [
                { content: 'Text', shown: 'Entire caption' },
                { content: 'LabelAndNumber', shown: 'Only label and number' },
                { content: 'CaptionText', shown: 'Only caption text' },
                page,
                position,
            ];
    }
}
