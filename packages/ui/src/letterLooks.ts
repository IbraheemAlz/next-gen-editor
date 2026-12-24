/**
 * What Word's Font dialog calls the lines under text, the marks on its letters
 * and the letters that grow together (issues #1208 / #912).
 */
import type { EmphasisMark, Ligatures, UnderlineStyle } from '@nge/core';

/** Every kind of underline, in Word's order; those with a `line` stand in the
 *  menu of the ribbon too, drawn as the browser draws them. */
export const UNDERLINE_STYLES = [
    { value: 'Single', label: 'Single', line: 'solid' },
    { value: 'Words', label: 'Words only' },
    { value: 'Double', label: 'Double', line: 'double' },
    { value: 'Thick', label: 'Thick' },
    { value: 'Dotted', label: 'Dotted', line: 'dotted' },
    { value: 'DottedHeavy', label: 'Thick dotted' },
    { value: 'Dashed', label: 'Dashed', line: 'dashed' },
    { value: 'DashedHeavy', label: 'Thick dashed' },
    { value: 'DashLong', label: 'Long dashes' },
    { value: 'DashLongHeavy', label: 'Thick long dashes' },
    { value: 'DotDash', label: 'Dash, dot' },
    { value: 'DotDashHeavy', label: 'Thick dash, dot' },
    { value: 'DotDotDash', label: 'Dash, dot, dot' },
    { value: 'DotDotDashHeavy', label: 'Thick dash, dot, dot' },
    { value: 'Wavy', label: 'Wavy', line: 'wavy' },
    { value: 'WavyHeavy', label: 'Thick wavy' },
    { value: 'WavyDouble', label: 'Double wavy' },
] as const satisfies readonly {
    value: Exclude<UnderlineStyle, 'None'>;
    label: string;
    line?: string;
}[];

export const EMPHASIS_MARKS = [
    { value: 'None', label: 'None' },
    { value: 'Dot', label: 'Dot above' },
    { value: 'Comma', label: 'Comma above' },
    { value: 'Circle', label: 'Circle above' },
    { value: 'UnderDot', label: 'Dot below' },
] as const satisfies readonly { value: EmphasisMark; label: string }[];

const kinds = (standard: boolean, contextual: boolean, others: boolean): Ligatures => ({
    standard,
    contextual,
    historical: others,
    discretional: others,
});

/** Word's five choices; a file may ask for others (`ligatureChoice`). */
export const LIGATURES = [
    { value: 'none', label: 'None', kinds: kinds(false, false, false) },
    { value: 'standard', label: 'Standard only', kinds: kinds(true, false, false) },
    { value: 'contextual', label: 'Standard and contextual', kinds: kinds(true, true, false) },
    { value: 'rare', label: 'Historical and discretionary', kinds: kinds(false, false, true) },
    { value: 'all', label: 'All', kinds: kinds(true, true, true) },
] as const;
export type LigatureChoice = (typeof LIGATURES)[number]['value'];

/** The choice that says `asked`; `undefined` where none of them does. */
export const ligatureChoice = (asked: Ligatures): LigatureChoice | undefined =>
    LIGATURES.find(
        ({ kinds: of }) =>
            of.standard === asked.standard &&
            of.contextual === asked.contextual &&
            of.historical === asked.historical &&
            of.discretional === asked.discretional,
    )?.value;
