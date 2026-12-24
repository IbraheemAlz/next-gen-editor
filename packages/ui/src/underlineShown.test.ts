import { describe, expect, it } from 'vitest';
import { underlineShown } from './underlineShown';

describe('underlineShown', () => {
    it('is the line the text has, whichever was chosen last', () => {
        expect(underlineShown({ underline: 'Double' }, false)).toBe('Double');
        expect(underlineShown({ underline: 'Single' }, false)).toBe('Single');
    });

    it('is none for text without a line, with several, or not known yet', () => {
        expect(underlineShown({ underline: 'None' }, false)).toBeUndefined();
        expect(underlineShown({ underline: 'Double' }, true)).toBeUndefined();
        expect(underlineShown(undefined, false)).toBeUndefined();
    });
});
