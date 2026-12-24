import { describe, expect, it } from 'vitest';
import { LANGUAGES, languageName, languagesFor, type LanguageSet } from './languages';

describe('the language list', () => {
    it('offers its own languages for text in one of them, and for none', () => {
        expect(languagesFor('de-DE')).toBe(LANGUAGES);
        expect(languagesFor('')).toBe(LANGUAGES);
    });

    it('has the language of the text in it, whatever it is', () => {
        const list = languagesFor('pt-BR');
        expect(list[0]).toEqual({ value: 'pt-BR', label: 'Brazilian Portuguese' });
        expect(list.slice(1)).toEqual(LANGUAGES);
    });

    it('offers the languages of one set of a run (issue #1375)', () => {
        const values = (current: string | undefined, set: LanguageSet) =>
            languagesFor(current, 'en', set).map((l) => l.value);
        expect(values(undefined, 'latin')).toEqual(['en-US', 'en-GB', 'fr-FR', 'de-DE', 'es-ES']);
        expect(values('ar-EG', 'complex_script')).toEqual(['ar-SA', 'ar-EG', 'he-IL']);
        expect(values('fa-IR', 'complex_script')[0]).toBe('fa-IR');
        expect(LANGUAGES.every((l) => l.set !== undefined)).toBe(true);
    });

    it('names a language in words, and one without a name by its tag', () => {
        expect(languageName('it-IT')).toMatch(/^Italian/);
        expect(languageName('pt-BR', 'ar')).toMatch(/البرتغالية/);
        expect(languageName('x-none')).toBe('x-none');
    });
});
