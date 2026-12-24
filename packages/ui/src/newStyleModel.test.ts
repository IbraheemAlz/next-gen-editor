import { describe, expect, it } from 'vitest';
import { proposedName } from './newStyleModel';

describe('proposedName', () => {
    it('is the first free number', () => {
        expect(proposedName([])).toBe('Style1');
        expect(proposedName(['Normal', 'Style1', 'Style3'])).toBe('Style2');
    });

    it('takes names that differ in case or blanks for one', () => {
        expect(proposedName(['STYLE1', ' style2 '])).toBe('Style3');
    });
});
