import { describe, expect, it } from 'vitest';
import { formatSpacingPt, parseSpacingPt } from './spacingPt';

describe('parseSpacingPt', () => {
    it('reads points, clamped to 0..=1584 and rounded to twips', () => {
        expect(parseSpacingPt('12')).toBe(12);
        expect(parseSpacingPt(' 7,5 ')).toBe(7.5);
        expect(parseSpacingPt('6.33')).toBe(6.35);
        expect(parseSpacingPt('-4')).toBe(0);
        expect(parseSpacingPt('99999')).toBe(1584);
        expect(parseSpacingPt('0')).toBe(0);
    });

    it('reads a blank or unreadable box as "no value"', () => {
        expect(parseSpacingPt('')).toBeUndefined();
        expect(parseSpacingPt('auto')).toBeUndefined();
    });
});

describe('formatSpacingPt', () => {
    it('is blank for a mixed selection and drops float noise', () => {
        expect(formatSpacingPt(undefined)).toBe('');
        expect(formatSpacingPt(0)).toBe('0');
        expect(formatSpacingPt(7.349999904632568)).toBe('7.35');
    });
});
