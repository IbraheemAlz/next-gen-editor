/* Issue #1186 — a long name keeps its beginning and its end. */
import { describe, expect, it } from 'vitest';
import { middleCut } from './middleCut';

/** Every letter one wide. */
const room = (width: number) => (text: string) => [...text].length <= width;

describe('middleCut', () => {
    it('leaves a name alone that fits', () => {
        expect(middleCut('Report.docx', room(11))).toBe('Report.docx');
    });

    it('takes the middle out, as little as it has to', () => {
        expect(middleCut('Quarterly report 2026.docx', room(17))).toBe('Quarterl…026.docx');
        expect(middleCut('Quarterly report 2026.docx', room(25))).toBe('Quarterly re…rt 2026.docx');
    });

    it('leaves no space beside the dots', () => {
        expect(middleCut('One two three.docx', room(9))).toBe('One…docx');
    });

    it('never cuts a letter from its marks', () => {
        const name = 'مُحَمَّد مُحَمَّد مُحَمَّد.docx';
        const cut = middleCut(name, (text) => text.length <= 22);
        const [head, tail] = cut.split('…');
        expect(name.startsWith(head!)).toBe(true);
        expect(name.endsWith(tail!)).toBe(true);
        expect(tail).not.toMatch(/^\p{M}/u);
        expect(name.slice(head!.length)).not.toMatch(/^\p{M}/u);
    });

    it('is the dots alone where nothing fits', () => {
        expect(middleCut('Report.docx', () => false)).toBe('…');
    });
});
