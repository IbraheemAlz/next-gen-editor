import { setInterfaceLanguage, t } from '@nge/core';
import { describe, expect, it } from 'vitest';
import { measureLabel, measureText, readMeasure, typedLength, typedPoints } from './measure';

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

    it('reads another unit behind the number, a comma and the sign of a share', () => {
        expect(readMeasure('2 cm', 'in', 0, 1584)).toBeCloseTo(56.69, 2);
        expect(readMeasure('18pt', 'in', 0, 1584)).toBe(18);
        expect(readMeasure('1,5', 'in', 0, 1584)).toBe(108);
        expect(readMeasure('60 cm', 'in', 0, 1584)).toBeUndefined();
        expect(readMeasure('12,5 %', '%', 0, 100)).toBe(12.5);
        expect(readMeasure('-45°', '°', -360, 360)).toBe(-45);
        expect(readMeasure('2 cm', '%', 0, 100)).toBeUndefined();
    });

    it('takes the largest value as it is shown, and holds it to the exact limit', () => {
        /* Three equal columns of a 6.5 in text area: 156 pt = 2.1666... in. */
        expect(readMeasure('2.17', 'in', 36, 156)).toBe(156);
        expect(readMeasure('2.18', 'in', 36, 156)).toBeUndefined();
    });
});

describe('typedLength', () => {
    it('counts a bare number in the unit of the box and reads any unit behind one', () => {
        expect(typedLength('0.5', 'in')).toBe(36);
        expect(typedLength('0.5', 'pt')).toBe(0.5);
        expect(typedLength('2.54 cm', 'pt')).toBeCloseTo(72, 6);
        expect(typedLength('12PT', 'in')).toBe(12);
        expect(typedLength('2 pi', 'in')).toBe(24);
        expect(typedLength('1,5"', 'pt')).toBe(108);
        expect(typedLength('٢٫٥٤ سم', 'in')).toBeCloseTo(72, 6);
        expect(typedLength('2 parsecs', 'in')).toBeNaN();
    });

    it('reads every unit the hint of a box names, in both languages', () => {
        const names = { en: [' with ', /, | or /], ar: [' بعده ', ' أو '] } as const;
        for (const hint of [
            'Points, or a number with cm, mm or in',
            'Inches, or a number with cm, mm or pt',
        ]) {
            for (const language of ['ar', 'en'] as const) {
                setInterfaceLanguage(language);
                const [before, between] = names[language];
                const units = t(hint).split(before)[1]!.split(between);
                expect(units).toHaveLength(3);
                for (const unit of units) {
                    expect(typedLength(`3 ${unit}`, 'in'), unit).toBeGreaterThan(0);
                }
            }
        }
    });
});

describe('typedPoints', () => {
    it('reads the unit, holds the value inside the limits and rounds to twips', () => {
        expect(typedPoints('0.5', 'in', -1584, 1584)).toBe(36);
        expect(typedPoints('-0,25', 'in', -1584, 1584)).toBe(-18);
        expect(typedPoints('99', 'in', -1584, 1584)).toBe(1584);
        expect(typedPoints('6.33', 'pt', 0, 1584)).toBe(6.35);
        expect(typedPoints('1 cm', 'pt', 0, 1584)).toBe(28.35);
        expect(typedPoints('', 'in', 0, 1584)).toBeUndefined();
        expect(typedPoints('auto', 'pt', 0, 1584)).toBeUndefined();
    });
});
