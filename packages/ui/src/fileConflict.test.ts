import { describe, expect, it } from 'vitest';
import { conflictWords, copyName } from './fileConflict';
import { versionOfBytes } from './fileVersion';

/* Issue #1058 - the question about a file that changed elsewhere. */

const format = (ms: number) => `<${ms}>`;

describe('conflictWords', () => {
    it('names the file, says since when it is another one, and what is lost', () => {
        const now = versionOfBytes(new Uint8Array(3), 1234);
        expect(conflictWords({ name: 'Report.docx', now }, format)).toEqual({
            title: 'The file was changed elsewhere',
            text:
                'Another program or another tab changed “Report.docx” since you opened or last ' +
                'saved it here (<1234>). If you replace it, those changes are lost. A copy keeps ' +
                'both.',
            copy: 'Save a copy…',
            replace: 'Replace the file',
        });
    });

    it('works without the time', () => {
        const now = versionOfBytes(new Uint8Array(3), undefined);
        expect(conflictWords({ name: 'a.docx', now }, format).text).toContain('saved it here. If');
    });

    it('a file that is gone is another question', () => {
        const words = conflictWords({ name: 'Report.docx', now: 'gone' }, format);
        expect(words.title).toBe('The file is no longer there');
        expect(words.text).toContain('“Report.docx” was moved, renamed or deleted');
        expect(words.replace).toBe('Save it there again');
    });

    it.each([
        ['nothing', 'The file could not be read', 'Nothing of “Book.docx” could be read'],
        ['in-part', 'Not all of the file could be read', 'Some of “Book.docx” could not be read'],
    ] as const)('a file that holds more (%s) stays, whatever is answered (#1209)', (now, title, why) => {
        const words = conflictWords({ name: 'Book.docx', now }, format);
        expect(words.title).toBe(title);
        expect(words.text).toContain(why);
        expect(words.text).toContain('The file stays as it is');
        expect(words.copy).toBe('Save as a new file');
        expect(words.replace).toBeUndefined();
    });
});

describe('copyName', () => {
    it.each([
        ['Report.docx', 'Report (2).docx'],
        ['Report (2).docx', 'Report (3).docx'],
        ['Report (9).docx', 'Report (10).docx'],
        ['Budget (2026).docx', 'Budget (2026) (2).docx'],
        ['v1.2 final.docx', 'v1.2 final (2).docx'],
        ['تقرير.docx', 'تقرير (2).docx'],
        ['notes', 'notes (2)'],
        ['(1).docx', '(1) (2).docx'],
    ])('%s: %s', (name, copy) => {
        expect(copyName(name)).toBe(copy);
    });
});
