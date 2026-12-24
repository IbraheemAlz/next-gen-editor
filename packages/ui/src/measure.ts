/**
 * measure — lengths in the page-layout dialogs: what a field shows for a
 * length in points, and what a typed text means. Pure and DOM-free.
 *
 * A field shows at most two decimals (Word's), so what it shows is not the
 * value: the owner keeps the exact points and writes them back only when the
 * user EDITED the field. Re-reading the text on OK turned a 70.9 pt margin
 * into the 0.98 in it was shown as, an edit nobody made (issue #812).
 */

/** The units the dialogs offer. */
export type MeasureUnit = 'in' | 'pt';

/** What the number in a field counts: a length, held in points, or a share or
 *  an angle, held as it is shown. */
export type FieldUnit = MeasureUnit | '%' | '°';

export const PT_PER_INCH = 72;

const PER_UNIT: Record<FieldUnit, number> = { in: PT_PER_INCH, pt: 1, '%': 1, '°': 1 };

/** The arrow keys' and the spin buttons' step, in the unit. */
export const MEASURE_STEP: Record<FieldUnit, number> = { in: 0.1, pt: 1, '%': 1, '°': 1 };

const round2 = (v: number): number => Math.round(v * 100) / 100;

/** The file stores twentieths of a point: lengths (pt) closer than that are
 *  the same. */
export function sameLength(a: number, b: number): boolean {
    return Math.abs(a - b) < 0.05;
}

/** What a field shows: two decimals at most, no trailing zeros. */
export function measureText(value: number, unit: FieldUnit): string {
    return String(round2(value / PER_UNIT[unit]));
}

const SUFFIX: Record<FieldUnit, string> = { in: '"', pt: ' pt', '%': '%', '°': '°' };

/** A value in a sentence: `1.83"` / `131.76 pt` / `45°`. */
export function measureLabel(value: number, unit: FieldUnit): string {
    return `${measureText(value, unit)}${SUFFIX[unit]}`;
}

/** The value a typed text stands for (points, for a length), or `undefined`
 *  when it is no number or lies outside `min ..= max`. The bounds are compared
 *  as they are SHOWN: a field whose largest value reads 2.17 takes a typed
 *  2.17. */
export function readMeasure(
    text: string,
    unit: FieldUnit,
    min: number,
    max: number,
): number | undefined {
    const typed = text.trim() === '' ? Number.NaN : Number(text);
    if (!Number.isFinite(typed)) return undefined;
    const shown = round2(typed);
    if (shown < round2(min / PER_UNIT[unit]) || shown > round2(max / PER_UNIT[unit])) {
        return undefined;
    }
    return Math.min(max, Math.max(min, typed * PER_UNIT[unit]));
}
