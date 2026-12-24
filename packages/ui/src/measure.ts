/**
 * measure — lengths in the page-layout dialogs and the boxes of the ribbon:
 * what a field shows for a length in points, and what a typed text means. Pure
 * and DOM-free.
 *
 * A field shows at most two decimals (Word's), so what it shows is not the
 * value: the owner keeps the exact points and writes them back only when the
 * user EDITED the field. Re-reading the text on OK turned a 70.9 pt margin
 * into the 0.98 in it was shown as, an edit nobody made (issue #812).
 */

/** The units the dialogs offer. */
export type MeasureUnit = 'in' | 'pt';

export const PT_PER_INCH = 72;

export const PT_PER: Record<MeasureUnit, number> = { in: PT_PER_INCH, pt: 1 };

/** The arrow keys' and the spin buttons' step, in the unit. */
export const MEASURE_STEP: Record<MeasureUnit, number> = { in: 0.1, pt: 1 };

const round2 = (v: number): number => Math.round(v * 100) / 100;

/** The file stores twentieths of a point: lengths (pt) closer than that are
 *  the same. */
export function sameLength(a: number, b: number): boolean {
    return Math.abs(a - b) < 0.05;
}

/** What a field shows: two decimals at most, no trailing zeros. */
export function measureText(pt: number, unit: MeasureUnit): string {
    return String(round2(pt / PT_PER[unit]));
}

/** A length in a sentence: `1.83"` / `131.76 pt`. */
export function measureLabel(pt: number, unit: MeasureUnit): string {
    return unit === 'in' ? `${measureText(pt, unit)}"` : `${measureText(pt, unit)} pt`;
}

/** The points a typed text stands for, or `undefined` when it is no number
 *  or lies outside `min ..= max` (points). The bounds are compared as they
 *  are SHOWN: a field whose largest value reads 2.17 takes a typed 2.17. */
export function readMeasure(
    text: string,
    unit: MeasureUnit,
    min: number,
    max: number,
): number | undefined {
    const typed = text.trim() === '' ? Number.NaN : Number(text);
    if (!Number.isFinite(typed)) return undefined;
    const shown = round2(typed);
    if (shown < round2(min / PT_PER[unit]) || shown > round2(max / PT_PER[unit])) {
        return undefined;
    }
    return Math.min(max, Math.max(min, typed * PT_PER[unit]));
}

/** The points a text typed into a box of the ribbon stands for, held inside
 *  `min ..= max`; `undefined` when it is no number. The document stores twips
 *  (1/20 pt). */
export function typedPoints(
    text: string,
    unit: MeasureUnit,
    min: number,
    max: number,
): number | undefined {
    const typed = Number.parseFloat(text.trim().replace(',', '.'));
    if (!Number.isFinite(typed)) return undefined;
    return Math.round(Math.min(max, Math.max(min, typed * PT_PER[unit])) * 20) / 20;
}
