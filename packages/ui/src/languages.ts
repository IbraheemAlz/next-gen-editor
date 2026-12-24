/**
 * languages — what the language list of the status bar offers (issue #1154).
 */

export const LANGUAGES: readonly { value: string; label: string }[] = [
    { value: 'en-US', label: 'English (US)' },
    { value: 'en-GB', label: 'English (UK)' },
    { value: 'ar-SA', label: 'Arabic (Saudi Arabia)' },
    { value: 'ar-EG', label: 'Arabic (Egypt)' },
    { value: 'fr-FR', label: 'French' },
    { value: 'de-DE', label: 'German' },
    { value: 'es-ES', label: 'Spanish' },
    { value: 'zh-CN', label: 'Chinese (Simplified)' },
    { value: 'ja-JP', label: 'Japanese' },
    { value: 'he-IL', label: 'Hebrew' },
];

/** The name of the language `tag`; the tag itself where nothing names it. */
export function languageName(tag: string): string {
    const offered = LANGUAGES.find((l) => l.value === tag);
    if (offered) return offered.label;
    try {
        return new Intl.DisplayNames('en', { type: 'language' }).of(tag) ?? tag;
    } catch {
        return tag;
    }
}

/** The list for text in `current`, which is in it too when it is a language
 *  the list does not offer (a document may be in any). */
export function languagesFor(current: string): readonly { value: string; label: string }[] {
    if (!current || LANGUAGES.some((l) => l.value === current)) return LANGUAGES;
    return [{ value: current, label: languageName(current) }, ...LANGUAGES];
}
