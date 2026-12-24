/* Issue #861 - the notice about text no font here has names its script. */
import { describe, expect, it } from 'vitest';
import { describeMissingText, missingFontNotice } from './missingFontNotice';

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
});
