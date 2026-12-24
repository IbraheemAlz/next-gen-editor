import { describe, expect, it } from 'vitest';
import { headingChoices, shows } from './headingNumbers';

const said = (rtl: boolean) => headingChoices(rtl).map((c) => c.markers.join(' | '));

describe('headingChoices', () => {
    it('offers the numbers of three levels, the word on the first alone', () => {
        expect(said(false)).toEqual(['1 | 1.1 | 1.1.1', 'Chapter 1 | 1.1 | 1.1.1']);
    });

    it('puts Arabic digits first in a right-to-left paragraph', () => {
        expect(said(true)).toEqual([
            '١ | ١.١ | ١.١.١',
            'الفصل ١ | ١.١ | ١.١.١',
            '1 | 1.1 | 1.1.1',
            'الفصل 1 | 1.1 | 1.1.1',
            'Chapter 1 | 1.1 | 1.1.1',
        ]);
    });
});

describe('shows', () => {
    const [plain, chapter] = headingChoices(false).map((c) => c.numbers);

    it('knows the choice the headings have', () => {
        expect(shows({ type: 'OWN', numbers: { word: '', arabic_digits: false } }, plain!)).toBe(true);
        expect(shows({ type: 'OWN', numbers: { ...plain! } }, chapter!)).toBe(false);
        expect(shows({ type: 'OWN', numbers: { ...plain!, arabic_digits: true } }, plain!)).toBe(false);
    });

    it('ticks none for no numbers, for those of a file and before the answer', () => {
        for (const other of [undefined, { type: 'OFF' }, { type: 'OTHER' }] as const) {
            expect(shows(other, plain!)).toBe(false);
        }
    });
});
