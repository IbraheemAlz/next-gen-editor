import { describe, expect, it } from 'vitest';
import { LANGUAGES, languageName, languagesFor } from './languages';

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

    it('names a language in words, and one without a name by its tag', () => {
        expect(languageName('ar-SA')).toBe('Arabic (Saudi Arabia)');
        expect(languageName('it-IT')).toMatch(/^Italian/);
        expect(languageName('x-none')).toBe('x-none');
    });
});
