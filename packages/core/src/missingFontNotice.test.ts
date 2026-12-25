/* Issue #861 - the notice about text no font here has names its script. */
import { describe, expect, it } from 'vitest';
import { describeMissingText, missingFontNotice, refusedFontNotice } from './missingFontNotice';

describe('missingFontNotice (#861)', () => {
    it('names the scripts, once each', () => {
        expect(describeMissingText('中文字')).toBe('Chinese text');
        expect(describeMissingText('中文กขด')).toBe('Chinese and Thai text');
        expect(describeMissingText('हिन्दी한국어')).toBe('Devanagari (Hindi) and Korean text');
        expect(describeMissingText('漢字かな')).toBe('Japanese text');
    });

    it('says letters or symbols for the rest', () => {
        expect(describeMissingText('ᚠ')).toBe('letters');
        expect(describeMissingText('⇒')).toBe('symbols');
        expect(describeMissingText('中⇒')).toBe('Chinese text, and symbols');
    });

    it('says the text is safe, and nothing for a document with no such text', () => {
        expect(missingFontNotice('')).toBeUndefined();
        const notice = missingFontNotice('中');
        expect(notice?.kind).toBe('missing-font');
        expect(notice?.detail).toBe(
            'This document has Chinese text. No font for it is loaded, so it is shown as boxes; ' +
                'the text itself is kept and saved.',
        );
    });

    it('names a font anybody may have, where there is one (#907)', () => {
        const action = (chars: string) => missingFontNotice(chars)?.action;
        const choose =
            'If you have a font file for it, choose it here. The editor keeps it in this browser ' +
            'for the next time.';
        expect(action('⇒')).toBe(choose);
        expect(action('中')).toBe(`${choose} A free font with these letters is “Noto Sans SC”.`);
        expect(action('かน')).toBe(
            `${choose} Free fonts with these letters are “Noto Sans JP” and “Noto Sans Thai”.`,
        );
        for (const c of 'かㄅ가กລខहবதతമಕગਕසမཀአԱაא') {
            expect(action(c), c).toMatch(/“Noto S(ans|erif) (?!CJK)/);
        }
    });
});

describe('refusedFontNotice (#1306)', () => {
    it('names the fonts by what is wrong with them, and says nothing for none', () => {
        expect(refusedFontNotice([])).toBeUndefined();
        const notice = refusedFontNotice([
            { family: 'House', reason: 'Restricted' },
            { family: 'Bent', reason: 'Unreadable' },
            { family: 'Yard', reason: 'Restricted' },
        ]);
        expect(notice?.title).toBe('3 fonts in this document cannot be used');
        expect(notice?.lines).toEqual([
            '“House” and “Yard”: the fonts do not allow use inside a document.',
            '“Bent”: the font file is damaged or missing.',
        ]);
        const one = refusedFontNotice([{ family: 'House', reason: 'Restricted' }]);
        expect(one?.title).toBe('A font in this document cannot be used');
        expect(one?.lines).toEqual(['“House”: the font does not allow use inside a document.']);
    });
});
