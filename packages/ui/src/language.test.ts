import { describe, expect, it } from 'vitest';
import { languageFor } from './language';

describe('the language of the interface (issue #454)', () => {
    it('is what the user chose', () => {
        expect(languageFor('ar', ['en-US'])).toBe('ar');
        expect(languageFor('en', ['ar-SA'])).toBe('en');
    });

    it('is the first language of the browser there are words for, until then', () => {
        expect(languageFor(null, ['ar-SA', 'en'])).toBe('ar');
        expect(languageFor(null, ['fr-FR', 'ar'])).toBe('ar');
        expect(languageFor(null, ['en-GB', 'ar'])).toBe('en');
        expect(languageFor(null, ['de', 'fr'])).toBe('en');
        expect(languageFor(null, [])).toBe('en');
        expect(languageFor('something else', ['ar'])).toBe('ar');
    });
});
