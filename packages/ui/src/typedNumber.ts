/** typedNumber - numbers as people type them. Pure, unit-tested. */

/** The digits a person types: Western, Arabic (٣) or Persian / Urdu (۳). */
export function toWesternDigits(text: string): string {
    return text.replace(/[\u0660-\u0669\u06F0-\u06F9]/g, (d) =>
        String((d.codePointAt(0) ?? 0) & 0xf),
    );
}

/** Its digits Western and the Arabic decimal mark (٫) a point: as a program
 *  reads it. */
export function plainNumber(text: string): string {
    return toWesternDigits(text).replaceAll('\u066B', '.');
}

/** A decimal number with a point, a comma or the Arabic mark (٫); NaN when
 *  it is none. "1,000" is none either: it is a thousand to one reader and
 *  one to another, and a guess would be applied without a word. */
export function typedDecimal(text: string): number {
    const plain = plainNumber(text.trim());
    if (plain === '' || /^-?[1-9]\d{0,2},\d{3}$/.test(plain)) return NaN;
    return Number(plain.replace(',', '.'));
}
