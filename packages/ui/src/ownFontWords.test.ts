/* Issue #1307 - what the "Your fonts" box says. */
import { describe, expect, it } from 'vitest';
import { addedLine, fontFilesNotice, ownFamilies, problemLines } from './ownFontWords';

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

describe('a font file chosen for text without a font (#907)', () => {
    const house = { file: 'a.ttf', family: 'House' };

    it('has nothing to say when the text is there', () => {
        expect(fontFilesNotice([], true)).toBeUndefined();
        expect(fontFilesNotice([house], false)).toBeUndefined();
    });

    it('says that the font has no such letters', () => {
        const notice = fontFilesNotice([house, house], true);
        expect(notice?.title).toBe('The font “House” was added');
        expect(notice?.detail).toMatch(/^It does not have the letters that are shown as boxes\./);
        expect(notice?.lines).toBeUndefined();
        const two = fontFilesNotice([house, { file: 'b.ttf', family: 'Yard' }], true);
        expect(two?.title).toBe('The fonts “House” and “Yard” were added');
        expect(two?.detail).toMatch(/^They do not have/);
    });

    it('says why a file is not a font, and that one is not kept', () => {
        const bad = fontFilesNotice([{ file: 'x.txt', problem: 'unreadable' }], true);
        expect(bad?.title).toBe('No font was added');
        expect(bad?.detail).toMatch(/^“x\.txt” is not a font file/);
        const gone = fontFilesNotice([{ ...house, problem: 'not-kept' }], false);
        expect(gone?.title).toBe('The font “House” was added');
        expect(gone?.detail).toMatch(/^“a\.ttf” can be used until this page is closed\./);
    });
});
