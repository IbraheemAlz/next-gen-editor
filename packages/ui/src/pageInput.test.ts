import { describe, expect, it } from 'vitest';
import { noSuchPage, parsePageInput } from './pageInput';

/* Issue #850 - the "Go to page" box refuses what is no page, in words. */

const ALL = { laid: 12, complete: true };
const SO_FAR = { laid: 4, complete: false };

describe('parsePageInput', () => {
    it('takes a page of the document', () => {
        expect(parsePageInput('1', ALL)).toEqual({ page: 1 });
        expect(parsePageInput(' 12 ', ALL)).toEqual({ page: 12 });
        expect(parsePageInput('007', ALL)).toEqual({ page: 7 });
    });

    it('reads Arabic and Persian digits', () => {
        expect(parsePageInput('١٢', ALL)).toEqual({ page: 12 });
        expect(parsePageInput('۷', ALL)).toEqual({ page: 7 });
    });

    it('lets the engine decide past the pages it has laid out so far', () => {
        expect(parsePageInput('40', SO_FAR)).toEqual({ page: 40 });
        expect(parsePageInput('40', undefined)).toEqual({ page: 40 });
    });

    it('says what is wrong with the rest', () => {
        expect(parsePageInput('', ALL)).toEqual({ refusal: 'Type a page number.' });
        expect(parsePageInput('   ', ALL)).toEqual({ refusal: 'Type a page number.' });
        for (const raw of ['three', '1.5', '-2', '1e3', '3a', '0x10']) {
            expect(parsePageInput(raw, ALL), raw).toEqual({
                refusal: 'Type the page as a number, for example 3.',
            });
        }
        expect(parsePageInput('0', ALL)).toEqual({ refusal: 'Page numbers start at 1.' });
        expect(parsePageInput('13', ALL)).toEqual({ refusal: 'This document has 12 pages.' });
        expect(parsePageInput('2', { laid: 1, complete: true })).toEqual({
            refusal: 'This document has 1 page.',
        });
    });

    it('never sends a number the engine cannot hold', () => {
        expect(parsePageInput('99999999999999999999', SO_FAR)).toHaveProperty('refusal');
        expect(parsePageInput('4294967296', undefined)).toHaveProperty('refusal');
    });
});

describe('noSuchPage', () => {
    it('names the number of pages once it is known', () => {
        expect(noSuchPage(40, SO_FAR)).toBe('This document has no page 40.');
        expect(noSuchPage(40, ALL)).toBe('This document has 12 pages.');
    });
});
