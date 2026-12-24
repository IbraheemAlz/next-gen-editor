/**
 * The language a voice needs for the text of the document (issue #1324), by its
 * letters: Arabic for Arabic ones, English for Latin ones. What a file says of
 * its languages is not asked: it is often wrong, and text that is typed says
 * nothing.
 */
export type TextLanguage = 'ar' | 'en';

export interface LanguageRun {
    readonly text: string;
    /** `undefined`: no letters, a number or a sign is read like what is
     *  around it. */
    readonly lang: TextLanguage | undefined;
}

const ARABIC = /\p{Script=Arabic}/u;
const LATIN = /\p{Script=Latin}/u;
const ANY_LETTER = /\p{L}/u;
const LETTER = /[\p{Script=Arabic}\p{Script=Latin}]/u;
/** Up to the next letter of the other kind; signs and numbers stay with the
 *  letters in front of them. */
const RUN =
    /[^\p{Script=Arabic}\p{Script=Latin}]*(?:(\p{Script=Arabic})\P{Script=Latin}*|\p{Script=Latin}\P{Script=Arabic}*)/gu;

/** `text`, cut where its language changes. */
export function byLanguage(text: string): readonly LanguageRun[] {
    const arabic = ARABIC.test(text);
    const latin = LATIN.test(text);
    if (!arabic || !latin) {
        return text === '' ? [] : [{ text, lang: arabic ? 'ar' : latin ? 'en' : undefined }];
    }
    return Array.from(text.matchAll(RUN), (run) => ({
        text: run[0],
        lang: run[1] === undefined ? 'en' : 'ar',
    }));
}

/** The language of the first letter of `text`. */
export function languageOf(text: string): TextLanguage | undefined {
    const letter = LETTER.exec(text)?.[0];
    return letter === undefined ? undefined : ARABIC.test(letter) ? 'ar' : 'en';
}

/** What a paragraph is read in: Arabic for a right-to-left one with an Arabic
 *  letter or with none at all (a number, a date), else the language of its first
 *  letter. An Arabic voice has no Hebrew letters: of those nothing is said. */
export function languageOfParagraph(text: string, rtl: boolean): TextLanguage | undefined {
    return rtl && (ARABIC.test(text) || !ANY_LETTER.test(text)) ? 'ar' : languageOf(text);
}
