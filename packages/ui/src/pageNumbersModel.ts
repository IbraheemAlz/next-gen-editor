/**
 * pageNumbersModel — what Insert > Page Numbers offers and the draft behind
 * its settings (issue #1050). Pure and DOM-free.
 */
import type {
    BridgeSectionGeometry,
    CaptionChapter,
    HeaderFooterArea,
    PageNumberPlace,
} from '@nge/core';
import { t } from './language';
import { readCount } from './lineNumbersModel';
import { toWesternDigits } from './typedNumber';

export type NumberedArea = Extract<HeaderFooterArea, 'Header' | 'Footer'>;

export const NUMBERED_AREAS: readonly NumberedArea[] = ['Header', 'Footer'];
export const NUMBER_PLACES: readonly PageNumberPlace[] = ['Left', 'Center', 'Right'];

/** Word's limits for the first number. */
export const START_AT = { min: 0, max: 32_767 } as const;

/** `w:fmt` values: Word's list, then the two that count in Arabic letters. */
export const PAGE_FORMATS: readonly { readonly id: string; readonly label: string }[] = [
    { id: 'decimal', label: '1, 2, 3, …' },
    { id: 'numberInDash', label: '- 1 -, - 2 -, - 3 -, …' },
    { id: 'lowerLetter', label: 'a, b, c, …' },
    { id: 'upperLetter', label: 'A, B, C, …' },
    { id: 'lowerRoman', label: 'i, ii, iii, …' },
    { id: 'upperRoman', label: 'I, II, III, …' },
    { id: 'arabicAlpha', label: 'أ، ب، ت، …' },
    { id: 'arabicAbjad', label: 'أ، ب، ج، …' },
];

/** The formats to choose from. One the document came with that is not in the
 *  list stays choosable, or OK would change it unseen. */
export function numberFormats(current: string, formats = PAGE_FORMATS): typeof PAGE_FORMATS {
    return formats.some((f) => f.id === current)
        ? formats
        : [...formats, { id: current, label: t('As in this document ({current})', { current }) }];
}

export interface NumberingDraft {
    format: string;
    /** "Start at" rather than "Continue from previous section". */
    restarts: boolean;
    /** What the box holds. */
    start: string;
    /** The number of the page's chapter in front of its own: "2-14". */
    inChapter: boolean;
    /** What a chapter begins with, and what stands between the two. */
    chapter: CaptionChapter;
}

export function numberingDraft(
    g:
        | Pick<
              BridgeSectionGeometry,
              'page_number_format' | 'page_number_start' | 'page_number_chapter'
          >
        | undefined,
): NumberingDraft {
    return {
        format: g?.page_number_format || 'decimal',
        restarts: g?.page_number_start !== undefined,
        start: String(g?.page_number_start ?? 1),
        inChapter: g?.page_number_chapter !== undefined,
        chapter: g?.page_number_chapter ?? { level: 1, separator: 'Hyphen' },
    };
}

/** The first number the draft asks for (none: the count goes on), or why
 *  what the box holds is none. */
export function firstNumber(
    d: Pick<NumberingDraft, 'restarts' | 'start'>,
): { startAt?: number } | { refusal: string } {
    if (!d.restarts) return {};
    const startAt = readCount(toWesternDigits(d.start), START_AT);
    if (startAt !== undefined) return { startAt };
    return { refusal: t('Enter a first page number from {min} to {max}.', START_AT) };
}
