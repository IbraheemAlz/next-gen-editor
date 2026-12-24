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
import { t } from './language';
import { toWesternDigits, typedDecimal } from './typedNumber';

/** The units the dialogs offer. */
export type MeasureUnit = 'in' | 'pt';

/** What the number in a field counts: a length, held in points, or a share or
 *  an angle, held as it is shown. */
export type FieldUnit = MeasureUnit | '%' | '°';

export const PT_PER_INCH = 72;

export const PT_PER: Record<FieldUnit, number> = { in: PT_PER_INCH, pt: 1, '%': 1, '°': 1 };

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
    return String(round2(value / PT_PER[unit]));
}

const SUFFIX: Record<Exclude<FieldUnit, 'pt'>, string> = { in: '"', '%': '%', '°': '°' };

/** A value in a sentence: `1.83"` / `131.76 pt` / `45°`. */
export function measureLabel(value: number, unit: FieldUnit): string {
    const text = measureText(value, unit);
    return unit === 'pt' ? t('{n} pt', { n: text }) : `${text}${SUFFIX[unit]}`;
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
    const typed =
        unit === 'in' || unit === 'pt'
            ? typedLength(text, unit)
            : typedDecimal(text.replace(SIGN_BEHIND, ''));
    if (!Number.isFinite(typed)) return undefined;
    const shown = round2(typed / PT_PER[unit]);
    if (shown < round2(min / PT_PER[unit]) || shown > round2(max / PT_PER[unit])) {
        return undefined;
    }
    return Math.min(max, Math.max(min, typed));
}

/** Behind a share or an angle. */
const SIGN_BEHIND = /\s*[%\u066A°]\s*$/;

/** Points per unit a length may be typed in, as in Word's boxes; the Arabic
 *  names are the Arabic Word's. */
const TYPED_UNITS: Readonly<Record<string, number>> = {
    pt: 1,
    pi: 12,
    in: PT_PER_INCH,
    '"': PT_PER_INCH,
    cm: PT_PER_INCH / 2.54,
    mm: PT_PER_INCH / 25.4,
    'نقطة': 1,
    'بوصة': PT_PER_INCH,
    'سم': PT_PER_INCH / 2.54,
    'مم': PT_PER_INCH / 25.4,
};

/** The points a person typed into a dialog's box: a bare number counts in
 *  `unit`, "2 cm" and "12 pt" say their own; NaN when it is no length. */
export function typedLength(text: string, unit: MeasureUnit): number {
    const [, digits = '', suffix = ''] =
        toWesternDigits(text.trim()).match(/^(-?[\d.,\u066B]+)\s*(\D*)$/) ?? [];
    const factor = suffix === '' ? PT_PER[unit] : TYPED_UNITS[suffix.toLowerCase()];
    return typedDecimal(digits) * (factor ?? NaN);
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
    const typed = typedLength(text, unit);
    if (!Number.isFinite(typed)) return undefined;
    return Math.round(Math.min(max, Math.max(min, typed)) * 20) / 20;
}
