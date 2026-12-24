import { describe, expect, it } from 'vitest';
import { measureLabel, measureText, readMeasure, typedPoints } from './measure';

describe('measureText', () => {
    it('shows two decimals at most and no trailing zeros', () => {
        expect(measureText(72, 'in')).toBe('1');
        expect(measureText(36, 'in')).toBe('0.5');
        expect(measureText(132, 'in')).toBe('1.83');
        expect(measureText(300, 'in')).toBe('4.17');
        expect(measureText(70.9, 'pt')).toBe('70.9');
        expect(measureText(0, 'in')).toBe('0');
    });

    it('names the unit in a sentence', () => {
        expect(measureLabel(396, 'in')).toBe('5.5"');
        expect(measureLabel(54, 'pt')).toBe('54 pt');
        expect(measureLabel(12.5, '%')).toBe('12.5%');
        expect(measureLabel(45, '°')).toBe('45°');
    });
});

describe('readMeasure', () => {
    it('reads a typed length in the unit', () => {
        expect(readMeasure('2.5', 'in', 36, 432)).toBe(180);
        expect(readMeasure(' 70.9 ', 'pt', 0, 1584)).toBe(70.9);
        expect(readMeasure('0', 'in', 0, 396)).toBe(0);
    });

    it('refuses what is no number and what lies outside the range', () => {
        for (const text of ['', '  ', 'abc', '1e', 'NaN', 'Infinity']) {
            expect(readMeasure(text, 'in', 36, 432), text).toBeUndefined();
        }
        expect(readMeasure('0.3', 'in', 36, 432)).toBeUndefined();
        expect(readMeasure('7', 'in', 36, 432)).toBeUndefined();
        expect(readMeasure('-1', 'in', 0, 1584)).toBeUndefined();
    });

    it('takes the largest value as it is shown, and holds it to the exact limit', () => {
        /* Three equal columns of a 6.5 in text area: 156 pt = 2.1666... in. */
        expect(readMeasure('2.17', 'in', 36, 156)).toBe(156);
        expect(readMeasure('2.18', 'in', 36, 156)).toBeUndefined();
    });
});

describe('typedPoints', () => {
    it('reads the unit, holds the value inside the limits and rounds to twips', () => {
        expect(typedPoints('0.5', 'in', -1584, 1584)).toBe(36);
        expect(typedPoints('-0,25', 'in', -1584, 1584)).toBe(-18);
        expect(typedPoints('99', 'in', -1584, 1584)).toBe(1584);
        expect(typedPoints('6.33', 'pt', 0, 1584)).toBe(6.35);
        expect(typedPoints('', 'in', 0, 1584)).toBeUndefined();
        expect(typedPoints('auto', 'pt', 0, 1584)).toBeUndefined();
    });
});
