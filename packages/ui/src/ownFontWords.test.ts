/* Issue #1307 - what the "Your fonts" box says. */
import { describe, expect, it } from 'vitest';
import { addedLine, ownFamilies, problemLines } from './ownFontWords';

const face = (family: string, bold = false, italic = false) => ({
    id: '',
    size: 0,
    family,
    bold,
    italic,
});

describe('own font words (#1307)', () => {
    it('names what was added once, and what was not by its file', () => {
        const added = [
            { file: 'a.ttf', family: 'House' },
            { file: 'b.ttf', family: 'House' },
            { file: 'c.ttf', family: 'Yard' },
            { file: 'd.txt', problem: 'unreadable' as const },
            { file: 'e.ttf', family: 'Dar', problem: 'not-kept' as const },
        ];
        expect(addedLine(added)).toBe('Added House and Yard.');
        expect(addedLine([])).toBe('');
        const [first, second, ...rest] = problemLines(added);
        expect(first).toMatch(/^“d\.txt” is not a font file/);
        expect(second).toMatch(/^“e\.ttf” can be used until this page is closed\./);
        expect(rest).toEqual([]);
    });

    it('lists a family once with its styles', () => {
        expect(
            ownFamilies([face('House'), face('House', true), face('House', true, true), face('Yard')]),
        ).toEqual([
            { family: 'House', styles: 'Regular, Bold, Bold Italic' },
            { family: 'Yard', styles: 'Regular' },
        ]);
    });
});
