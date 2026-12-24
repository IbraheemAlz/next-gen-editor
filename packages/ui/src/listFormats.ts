/**
 * listFormats — the bullets and the number formats the arrows beside the two
 * list buttons offer (issue #1221). Pure, unit-tested.
 */
import type { ListFormat } from '@nge/core';

export type NumberFormat = Extract<ListFormat, { type: 'NUMBER' }>;

export interface Bullet {
    readonly text: string;
    readonly name: string;
}

/** Every one is drawn by a face the editor ships. */
export const BULLETS: readonly Bullet[] = [
    { text: '•', name: 'Round bullet' },
    { text: '○', name: 'Hollow bullet' },
    { text: '■', name: 'Square bullet' },
    { text: '–', name: 'Dash' },
    { text: '➤', name: 'Arrow' },
    { text: '✓', name: 'Check mark' },
];

export interface NumberRow {
    readonly format: NumberFormat;
    /** Its first three items. */
    readonly sample: string;
    readonly dir: 'ltr' | 'rtl';
}

/** The pattern of the digits Arabic text is written with, as the engine
 *  spells it (`engine::ARABIC_DIGITS`). */
export const ARABIC_DIGITS = '١, ٢, ٣, ...';

/** The first three counters of the formats, by the token of the file. */
const COUNTERS: Readonly<Record<string, readonly string[]>> = {
    decimal: ['1', '2', '3'],
    upperLetter: ['A', 'B', 'C'],
    lowerLetter: ['a', 'b', 'c'],
    upperRoman: ['I', 'II', 'III'],
    lowerRoman: ['i', 'ii', 'iii'],
    custom: ['١', '٢', '٣'],
    arabicAlpha: ['أ', 'ب', 'ت'],
    arabicAbjad: ['أ', 'ب', 'ج'],
};

const row = (dir: NumberRow['dir'], format: string, before: string, after: string): NumberRow => ({
    dir,
    format: {
        type: 'NUMBER',
        format,
        ...(format === 'custom' ? { pattern: ARABIC_DIGITS } : {}),
        before,
        after,
    },
    sample: (COUNTERS[format] ?? []).map((n) => before + n + after).join('  '),
});

const LATIN: readonly NumberRow[] = [
    row('ltr', 'decimal', '', '.'),
    row('ltr', 'decimal', '', ')'),
    row('ltr', 'decimal', '(', ')'),
    row('ltr', 'upperLetter', '', '.'),
    row('ltr', 'lowerLetter', '', '.'),
    row('ltr', 'lowerLetter', '', ')'),
    row('ltr', 'upperRoman', '', '.'),
    row('ltr', 'lowerRoman', '', '.'),
];

const ARABIC: readonly NumberRow[] = [
    row('rtl', 'custom', '', '.'),
    row('rtl', 'arabicAlpha', '', '.'),
    row('rtl', 'arabicAlpha', '', ' -'),
    row('rtl', 'arabicAbjad', '', '.'),
];

/** The number formats, those of the paragraph's own script first. */
export const numberRows = (rtl: boolean): readonly NumberRow[] =>
    rtl ? [...ARABIC, ...LATIN] : [...LATIN, ...ARABIC];

/** Does a list that shows `now` have the format `row` offers? */
export function isShown(now: ListFormat | undefined, row: ListFormat): boolean {
    if (now?.type === 'BULLET' && row.type === 'BULLET') return now.text === row.text;
    if (now?.type !== 'NUMBER' || row.type !== 'NUMBER') return false;
    return (
        now.format === row.format &&
        now.pattern === row.pattern &&
        now.before === row.before &&
        now.after === row.after
    );
}
