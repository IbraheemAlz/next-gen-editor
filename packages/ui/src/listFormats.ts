/**
 * listFormats — the bullets, the number formats and the lists with several
 * levels the arrows beside the two list buttons offer (issues #1221 / #1223):
 * those of Word for the web in its order (measured 2026-12-24), and in a
 * right-to-left paragraph those of Arabic text in front of them. Pure,
 * unit-tested.
 */
import type { ListFormat, ListFormatInUse, ListScheme } from '@nge/core';

/** One choice, in a cell of a menu's grid. */
export interface FormatCell {
    readonly format: ListFormat;
    /** What stands in front of its first three items; of a list with several
     *  levels, one item on each of the first three. */
    readonly markers: readonly string[];
    /** The name of a sign. A number says itself. */
    readonly name?: string;
}

export const BULLET_COLUMNS = 6;
export const NUMBER_COLUMNS = 5;

const bullet = (text: string, name: string): FormatCell => ({
    format: { type: 'BULLET', text },
    markers: [text],
    name,
});

/** Every one is drawn by a face the editor ships. */
export const BULLETS: readonly FormatCell[] = [
    bullet('•', 'Round bullet'),
    bullet('◦', 'Hollow bullet'),
    bullet('▪', 'Square bullet'),
    bullet('▫', 'Hollow square'),
    bullet('★', 'Star'),
    bullet('→', 'Arrow'),
    bullet('+', 'Plus sign'),
    bullet('–', 'Dash'),
    bullet('♦', 'Diamond'),
    bullet('◊', 'Hollow diamond'),
    bullet('❖', 'Four diamonds'),
    bullet('➢', 'Arrowhead'),
    bullet('☺', 'Smiling face'),
    bullet('☹', 'Frowning face'),
    bullet('✓', 'Check mark'),
    bullet('×', 'Cross'),
    bullet('❑', 'Box with a shadow'),
];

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

const number = (format: string, before: string, after: string): FormatCell => ({
    format: {
        type: 'NUMBER',
        format,
        ...(format === 'custom' ? { pattern: ARABIC_DIGITS } : {}),
        before,
        after,
    },
    markers: (COUNTERS[format] ?? []).map((n) => before + n + after),
});

const LATIN: readonly FormatCell[] = [
    ['', '.'] as const,
    ['', ')'] as const,
    ['(', ')'] as const,
].flatMap(([before, after]) =>
    ['upperRoman', 'upperLetter', 'decimal', 'lowerLetter', 'lowerRoman'].map((format) =>
        number(format, before, after),
    ),
);

const ARABIC: readonly FormatCell[] = [
    number('custom', '', '.'),
    number('arabicAlpha', '', '.'),
    number('arabicAbjad', '', '.'),
    number('custom', '', ' -'),
    number('arabicAlpha', '', ' -'),
    number('custom', '', ')'),
    number('arabicAlpha', '', ')'),
    number('arabicAbjad', '', ')'),
    number('custom', '(', ')'),
    number('arabicAlpha', '(', ')'),
];

/** The number formats for a paragraph of this direction. */
export const numberCells = (rtl: boolean): readonly FormatCell[] =>
    rtl ? [...ARABIC, ...LATIN] : LATIN;

const levels = (scheme: ListScheme, markers: string, name?: string): FormatCell => ({
    format: { type: 'LEVELS', scheme },
    markers: markers.split(' '),
    ...(name === undefined ? {} : { name }),
});

const LEVELS: readonly FormatCell[] = [
    levels('OUTLINE', '1. 1.1. 1.1.1.'),
    levels('BRACKETS', '1) a) i)'),
    levels('SIGNS', '❖ ➢ ▪', 'Four diamonds, arrowhead, square'),
];

const ARABIC_LEVELS: readonly FormatCell[] = [
    levels('ARABIC_OUTLINE', '١. ١.١. ١.١.١.'),
    levels('ARABIC', '١) أ) (١)'),
];

/** The lists with several levels for a paragraph of this direction. */
export const levelCells = (rtl: boolean): readonly FormatCell[] =>
    rtl ? [...ARABIC_LEVELS, ...LEVELS] : LEVELS;

/** The language the letters of a list's markers are read out in, whatever the
 *  interface speaks: "A." and "Chapter 1" are no words of it. */
export const languageOf = (markers: readonly string[]): 'ar' | 'en' | undefined => {
    if (markers.some((marker) => /\p{Script_Extensions=Arabic}/u.test(marker))) return 'ar';
    return markers.some((marker) => /\p{Script=Latin}/u.test(marker)) ? 'en' : undefined;
};

/** The formats the document uses, of the kind the menu is for. */
export const documentCells = (
    used: readonly ListFormatInUse[],
    kind: 'BULLET' | 'NUMBER',
): readonly FormatCell[] =>
    used
        .filter(({ format }) => format.type === kind)
        .map(({ format, first }) => {
            const sign = kind === 'BULLET' ? first.slice(0, 1) : undefined;
            const name = BULLETS.find((own) => own.markers[0] === sign?.[0])?.name;
            return { format, markers: sign ?? first, ...(name === undefined ? {} : { name }) };
        });

/** Are these the same choice? */
export function sameFormat(a: ListFormat | undefined, b: ListFormat): boolean {
    if (a?.type === 'BULLET' && b.type === 'BULLET') return a.text === b.text;
    if (a?.type === 'LEVELS' && b.type === 'LEVELS') return a.scheme === b.scheme;
    if (a?.type !== 'NUMBER' || b.type !== 'NUMBER') return false;
    return (
        a.format === b.format &&
        a.pattern === b.pattern &&
        a.before === b.before &&
        a.after === b.after
    );
}
