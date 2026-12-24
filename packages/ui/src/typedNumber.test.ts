import { describe, expect, it } from 'vitest';
import { plainNumber, typedDecimal } from './typedNumber';

describe('typedDecimal', () => {
    it('reads the decimal marks and digits people type', () => {
        for (const [typed, value] of [
            ['20.5', 20.5],
            ['20,5', 20.5],
            ['0,125', 0.125],
            ['.5', 0.5],
            ['5.', 5],
            ['-3,5', -3.5],
            ['١٢', 12],
            ['٢٠٫٥', 20.5],
            ['۲۰٫۵', 20.5],
        ] as const) {
            expect(typedDecimal(typed), typed).toBe(value);
        }
    });

    it('gives a number box the keys it takes', () => {
        expect(['٣', '۳', '٫', '٤٢', 'x'].map(plainNumber)).toEqual(['3', '3', '.', '42', 'x']);
    });

    it('does not guess what is no plain number', () => {
        for (const typed of ['', ' ', '-', '1,000', '1.000,5', '1,2,3', '١٬٠٠٠', 'wide']) {
            expect(typedDecimal(typed), typed).toBeNaN();
        }
    });
});
