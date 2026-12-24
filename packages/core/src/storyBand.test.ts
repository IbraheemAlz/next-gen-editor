/* Issue #162 - which header or footer a story belongs to. */
import { describe, expect, it } from 'vitest';
import { bandOf } from './storyBand';

describe('bandOf', () => {
    it('a header and a footer are their own', () => {
        expect(bandOf({ area: 'Header' })).toBe('Header');
        expect(bandOf({ area: 'Footer', band: undefined })).toBe('Footer');
    });

    it('a text box is in the one it stands in', () => {
        expect(bandOf({ area: 'TextBox', band: 'Header' })).toBe('Header');
        expect(bandOf({ area: 'TextBox', band: 'Footer' })).toBe('Footer');
    });

    it('the body, its text boxes and its notes are in none', () => {
        expect(bandOf(undefined)).toBeUndefined();
        expect(bandOf({ area: 'TextBox' })).toBeUndefined();
        expect(bandOf({ area: 'Footnote' })).toBeUndefined();
        expect(bandOf({ area: 'Endnote' })).toBeUndefined();
    });
});
