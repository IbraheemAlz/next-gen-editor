/**
 * languages — what the language list of the status bar offers (issue #1154), and
 * "Edit style" for each set of a run (issue #1375).
 */

/** Text is Latin or in a complex script, and speaks a language of its own in
 *  each (`engine/src/text_language.rs`); East Asian text has a third. */
export type LanguageSet = 'latin' | 'complex_script' | 'east_asian';

export interface Language {
    value: string;
    label: string;
    /** Absent for the language of a document the list does not offer. */
    set?: LanguageSet;
}

export const LANGUAGES: readonly Language[] = [
    { value: 'en-US', label: 'English (US)', set: 'latin' },
    { value: 'en-GB', label: 'English (UK)', set: 'latin' },
    { value: 'ar-SA', label: 'Arabic (Saudi Arabia)', set: 'complex_script' },
    { value: 'ar-EG', label: 'Arabic (Egypt)', set: 'complex_script' },
    { value: 'fr-FR', label: 'French', set: 'latin' },
    { value: 'de-DE', label: 'German', set: 'latin' },
    { value: 'es-ES', label: 'Spanish', set: 'latin' },
    { value: 'zh-CN', label: 'Chinese (Simplified)', set: 'east_asian' },
    { value: 'ja-JP', label: 'Japanese', set: 'east_asian' },
    { value: 'he-IL', label: 'Hebrew', set: 'complex_script' },
];

/** The name of the language `tag` in the language `of` the interface; the tag
 *  itself where nothing names it. */
export function languageName(tag: string, of = 'en'): string {
    try {
        return new Intl.DisplayNames(of, { type: 'language' }).of(tag) ?? tag;
    } catch {
        return tag;
    }
}

/** The list for text in `current`, of one `set` when it is named; `current` is
 *  in it too when it is a language the list does not offer (a document may be in
 *  any). */
export function languagesFor(
    current: string | undefined,
    of = 'en',
    set?: LanguageSet,
): readonly Language[] {
    const offered = set ? LANGUAGES.filter((l) => l.set === set) : LANGUAGES;
    if (!current || offered.some((l) => l.value === current)) return offered;
    return [{ value: current, label: languageName(current, of) }, ...offered];
}
