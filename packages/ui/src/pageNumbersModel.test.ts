import { describe, expect, it } from 'vitest';
import { firstNumber, numberFormats, numberingDraft } from './pageNumbersModel';

describe('the page number settings (#1050)', () => {
    it('open on what the section has', () => {
        const alone = { inChapter: false, chapter: { level: 1, separator: 'Hyphen' } };
        expect(numberingDraft(undefined)).toEqual({
            format: 'decimal',
            restarts: false,
            start: '1',
            ...alone,
        });
        expect(numberingDraft({ page_number_format: 'upperRoman', page_number_start: 0 })).toEqual({
            format: 'upperRoman',
            restarts: true,
            start: '0',
            ...alone,
        });
        /* Issue #1194 */
        const chapter = { level: 2, separator: 'EmDash' } as const;
        expect(
            numberingDraft({ page_number_format: 'decimal', page_number_chapter: chapter }),
        ).toMatchObject({ inChapter: true, chapter });
    });

    it('keep a format the list does not have', () => {
        const ids = (current: string) => numberFormats(current).map((f) => f.id);
        expect(ids('chicago')).toEqual([...ids('decimal'), 'chicago']);
        expect(ids('lowerRoman')).toEqual(ids('decimal'));
    });

    it('read the first number, in Arabic digits too', () => {
        const first = (start: string, restarts = true) =>
            firstNumber({ restarts, start });
        expect(first('7')).toEqual({ startAt: 7 });
        expect(first('٣٢')).toEqual({ startAt: 32 });
        expect(first('0')).toEqual({ startAt: 0 });
        expect(first('nonsense', false)).toEqual({});
        for (const none of ['', '-1', '1.5', '32768', 'iv']) {
            expect(first(none), none).toHaveProperty('refusal');
        }
    });
});
