import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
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

    it('is what the menu marks', () => {
        const file = fileURLToPath(new URL('./UnderlineStyleDropdown.tsx', import.meta.url));
        expect(readFileSync(file, 'utf8')).toContain('aria-checked={shown() === s.value}');
    });
});
