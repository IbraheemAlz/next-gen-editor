/**
 * Issue #861 — text the editor has no font for (`FontRegistry.unavailable()`),
 * worded for the user. It is painted as boxes, so a reader would take it for
 * lost; the notice names the script and says the text is safe.
 *
 * Headless and pure: `@nge/ui`'s `RecoveryBanner` renders it.
 */
import type { RecoveryNotice } from './recovery';
import type { FontRefusal, RefusedFont } from './types';

/** What people call the writing. The first match names a character. */
const SCRIPTS: readonly (readonly [RegExp, string])[] = [
    [/[\p{sc=Hiragana}\p{sc=Katakana}]/u, 'Japanese'],
    [/[\p{sc=Han}\p{sc=Bopomofo}]/u, 'Chinese'],
    [/\p{sc=Hangul}/u, 'Korean'],
    [/\p{sc=Thai}/u, 'Thai'],
    [/\p{sc=Devanagari}/u, 'Devanagari (Hindi)'],
    [/\p{sc=Bengali}/u, 'Bengali'],
    [/\p{sc=Tamil}/u, 'Tamil'],
    [/\p{sc=Telugu}/u, 'Telugu'],
    [/\p{sc=Malayalam}/u, 'Malayalam'],
    [/\p{sc=Kannada}/u, 'Kannada'],
    [/\p{sc=Gujarati}/u, 'Gujarati'],
    [/\p{sc=Gurmukhi}/u, 'Gurmukhi (Punjabi)'],
    [/\p{sc=Sinhala}/u, 'Sinhala'],
    [/\p{sc=Myanmar}/u, 'Myanmar (Burmese)'],
    [/\p{sc=Khmer}/u, 'Khmer'],
    [/\p{sc=Lao}/u, 'Lao'],
    [/\p{sc=Tibetan}/u, 'Tibetan'],
    [/\p{sc=Ethiopic}/u, 'Ethiopic (Amharic)'],
    [/\p{sc=Armenian}/u, 'Armenian'],
    [/\p{sc=Georgian}/u, 'Georgian'],
    [/\p{sc=Hebrew}/u, 'Hebrew'],
    [/\p{sc=Arabic}/u, 'Arabic'],
];

/** `Chinese and Thai text, and symbols`; `''` for no characters. */
export function describeMissingText(chars: string): string {
    const scripts = new Set<string>();
    let [letters, symbols] = [false, false];
    for (const c of chars) {
        const script = SCRIPTS.find(([test]) => test.test(c))?.[1];
        if (script) scripts.add(script);
        else if (/[\p{L}\p{M}]/u.test(c)) letters = true;
        else symbols = true;
    }
    /* Japanese is written with Han characters too. */
    if (scripts.has('Japanese')) scripts.delete('Chinese');
    const list = new Intl.ListFormat('en');
    const text = scripts.size > 0 ? `${list.format(scripts)} text` : '';
    const rest = [letters ? 'letters' : '', symbols ? 'symbols' : ''].filter((s) => s !== '');
    if (text === '') return list.format(rest);
    return rest.length > 0 ? `${text}, and ${list.format(rest)}` : text;
}

/** The notice for the characters no font here has; none for no characters. */
export function missingFontNotice(chars: string): RecoveryNotice | undefined {
    const what = describeMissingText(chars);
    if (what === '') return undefined;
    return {
        kind: 'missing-font',
        title: `No font for the ${what}`,
        detail:
            `This document has ${what}. No font for it is loaded, so it is shown as boxes; ` +
            'the text itself is kept and saved.',
        action:
            'If you have a font file for it, add it with “Add a font…” at the end of the font list. ' +
            'Another application that has the font, such as Word, shows it in the saved file.',
    };
}

const quoted = (names: readonly string[]): string =>
    new Intl.ListFormat('en').format(names.map((name) => `“${name}”`));

const REFUSALS: Record<FontRefusal, (names: readonly string[]) => string> = {
    Restricted: (names) =>
        `${quoted(names)}: the ${names.length === 1 ? 'font does' : 'fonts do'} not allow use ` +
        'inside a document.',
    Unreadable: (names) =>
        `${quoted(names)}: the font ${names.length === 1 ? 'file is' : 'files are'} damaged or missing.`,
};

/** Issue #1306 - the fonts inside the open document that are not used; none
 *  for none. */
export function refusedFontNotice(refused: readonly RefusedFont[]): RecoveryNotice | undefined {
    if (refused.length === 0) return undefined;
    const one = refused.length === 1;
    const lines = (Object.keys(REFUSALS) as FontRefusal[]).flatMap((reason) => {
        const names = refused.filter((f) => f.reason === reason).map((f) => f.family);
        return names.length > 0 ? [REFUSALS[reason](names)] : [];
    });
    return {
        kind: 'document-fonts',
        title: `${one ? 'A font' : `${refused.length} fonts`} in this document cannot be used`,
        detail:
            `Text in ${one ? 'it' : 'them'} is shown in another font, so lines and pages may ` +
            'break elsewhere. The document itself is not changed.',
        lines,
        action:
            `If you have the ${one ? 'font file' : 'font files'}, add ${one ? 'it' : 'them'} with ` +
            '“Add a font…” at the end of the font list.',
    };
}

/** How many fonts the notice names. */
const NAMED = 3;
/** A font the document's own font table does not list comes as the engine
 *  spells it, `sakkal-majalla`. */
const readable = (name: string): string =>
    /[\p{Lu}\s]/u.test(name)
        ? name
        : name.replaceAll('-', ' ').replace(/(^| )\p{Ll}/gu, (start) => start.toUpperCase());

/** Issue #907 - the fonts of the document that others stand in for
 *  (`FontRegistry.replaced()`), said while a click can bring them; none for
 *  none. */
export function replacedFontNotice(names: readonly string[]): RecoveryNotice | undefined {
    if (names.length === 0) return undefined;
    const more = names.length - NAMED;
    const shown = names.slice(0, NAMED).map((name) => `“${readable(name)}”`);
    const list = new Intl.ListFormat('en').format(more > 0 ? [...shown, `${more} more`] : shown);
    return {
        kind: 'replaced-fonts',
        title: `This document uses ${list}, shown with other fonts`,
        detail:
            'Lines and pages may break elsewhere. If this computer has the fonts, the editor can ' +
            'use them; the browser asks you once, and the fonts stay on this computer.',
    };
}

/** Issue #1135 - the fonts the editor starts with and has not got
 *  (`FontRegistry.awaited()`); none for no names. */
export function awaitedFontNotice(names: readonly string[]): RecoveryNotice | undefined {
    if (names.length === 0) return undefined;
    const one = names.length === 1;
    const list = new Intl.ListFormat('en').format(names.map((name) => `“${name}”`));
    return {
        kind: 'awaited-font',
        title: `The ${one ? 'font' : 'fonts'} ${list} could not be loaded`,
        detail:
            'Text is shown in another font for now, so lines and pages may break elsewhere. ' +
            'The document itself is not changed.',
        action:
            `The editor keeps asking for the ${one ? 'font' : 'fonts'}. ` +
            'Check your internet connection.',
    };
}
