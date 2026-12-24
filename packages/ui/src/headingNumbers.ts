/**
 * headingNumbers — the numbers "Numbered headings" offers (issue #1224): what
 * the headings of the first three levels show with each, those of Arabic text
 * first in a right-to-left paragraph. Pure, unit-tested.
 */
import type { HeadingNumbering, HeadingNumbers } from '@nge/core';

export interface HeadingChoice {
    readonly numbers: HeadingNumbers;
    /** In front of a Heading 1, a Heading 2 and a Heading 3. */
    readonly markers: readonly string[];
}

const choice = (word: string, arabic_digits: boolean): HeadingChoice => {
    const levels = arabic_digits ? ['١', '١.١', '١.١.١'] : ['1', '1.1', '1.1.1'];
    return {
        numbers: { word, arabic_digits },
        markers: levels.map((n, level) => (level === 0 && word !== '' ? `${word} ${n}` : n)),
    };
};

const PLAIN = choice('', false);
const CHAPTER = choice('Chapter', false);
const FASL = 'الفصل';

export const headingChoices = (rtl: boolean): readonly HeadingChoice[] =>
    rtl
        ? [choice('', true), choice(FASL, true), PLAIN, choice(FASL, false), CHAPTER]
        : [PLAIN, CHAPTER];

/** Do the headings show these numbers? */
export const shows = (shown: HeadingNumbering | undefined, numbers: HeadingNumbers): boolean =>
    shown?.type === 'OWN' &&
    shown.numbers.word === numbers.word &&
    shown.numbers.arabic_digits === numbers.arabic_digits;
