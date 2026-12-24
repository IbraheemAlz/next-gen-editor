/**
 * captionModel — the decisions of the Caption dialog (issue #866): which
 * labels it offers, what it suggests for what is selected, and the caption
 * as it will read.
 */
import type {
    CaptionChapter,
    CaptionLabel,
    CaptionNumber,
    CaptionSubject,
} from '@nge/core';

/** The numbers a label starts with, in the order of [`NUMBERS`]. */
const FIRST = ['1', 'a', 'A', 'i', 'I', 'أ', 'أ'];

export const NUMBERS: readonly { number: CaptionNumber; shown: string }[] = [
    { number: 'Arabic', shown: '1, 2, 3, …' },
    { number: 'LowerLetter', shown: 'a, b, c, …' },
    { number: 'UpperLetter', shown: 'A, B, C, …' },
    { number: 'LowerRoman', shown: 'i, ii, iii, …' },
    { number: 'UpperRoman', shown: 'I, II, III, …' },
    { number: 'ArabicAlpha', shown: 'أ، ب، ت، …' },
    { number: 'ArabicAbjad', shown: 'أ، ب، ج، …' },
];

const LABELS = {
    latin: { Picture: 'Figure', Table: 'Table', Equation: 'Equation' },
    arabic: { Picture: 'شكل', Table: 'جدول', Equation: 'معادلة' },
} as const;

/** Labels are one sequence when Word's `SEQ` name for them is: whatever the
 *  case, and with a space as an underscore. */
export const sameLabel = (a: string, b: string): boolean => {
    const sequence = (l: string) => l.trim().replace(/\s/gu, '_').toLowerCase();
    return sequence(a) === sequence(b);
};

/** The labels to choose from: Word's three (the Arabic ones first where the
 *  text runs right to left), then the document's own. */
export function offeredLabels(used: readonly CaptionLabel[], rtl: boolean): string[] {
    const latin = Object.values<string>(LABELS.latin);
    const all = rtl ? [...Object.values<string>(LABELS.arabic), ...latin] : latin;
    for (const { label } of used) {
        if (!all.some((l) => sameLabel(l, label))) all.push(label);
    }
    return all;
}

/** What to suggest. A table is captioned above, all else below, as in Word;
 *  text keeps the label chosen last, if it is still offered. */
export function suggested(
    subject: CaptionSubject,
    rtl: boolean,
    offered: readonly string[],
    last: string | undefined,
): { label: string; above: boolean } {
    const labels = LABELS[rtl ? 'arabic' : 'latin'];
    if (subject === 'Table') return { label: labels.Table, above: true };
    const kept = subject === 'Text' && last !== undefined && offered.includes(last);
    return { label: kept ? last : labels.Picture, above: false };
}

/** The headings a chapter can begin with. */
export const CHAPTER_LEVELS = [1, 2, 3, 4, 5, 6, 7, 8, 9] as const;

/** What can stand between the chapter's number and the caption's. */
export const SEPARATORS: readonly {
    separator: CaptionChapter['separator'];
    sign: string;
    shown: string;
}[] = [
    { separator: 'Hyphen', sign: '-', shown: '- (hyphen)' },
    { separator: 'Period', sign: '.', shown: '. (period)' },
    { separator: 'Colon', sign: ':', shown: ': (colon)' },
    { separator: 'EmDash', sign: '\u2014', shown: '\u2014 (em dash)' },
    { separator: 'EnDash', sign: '\u2013', shown: '\u2013 (en dash)' },
];

/** The chapter's number in front of the caption's: "2-". */
export const chapterPart = (
    chapter: { above: string; below: string },
    above: boolean,
    separator: CaptionChapter['separator'],
): string =>
    (above ? chapter.above : chapter.below) +
    (SEPARATORS.find((s) => s.separator === separator)?.sign ?? '');

/** The label and number of the next caption: "Figure 3", "Figure 2-1". */
export function numbered(
    used: readonly CaptionLabel[],
    c: {
        label: string;
        number: CaptionNumber;
        above: boolean;
        withoutLabel: boolean;
        /** {@link chapterPart}, for one that counts in its chapter. */
        chapter?: string;
    },
): string {
    const of = used.find((u) => sameLabel(u.label, c.label));
    const next = (c.above ? of?.above : of?.below) ?? FIRST;
    const own = next[NUMBERS.findIndex((n) => n.number === c.number)] ?? '';
    const shown = `${c.chapter ?? ''}${own}`;
    return c.withoutLabel ? shown : `${c.label.trim()} ${shown}`;
}
