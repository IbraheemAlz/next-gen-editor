/**
 * Issue #861 — text the editor has no font for (`FontRegistry.unavailable()`),
 * worded for the user. It is painted as boxes, so a reader would take it for
 * lost; the notice names the script and says the text is safe.
 *
 * Headless and pure: `@nge/ui`'s `RecoveryBanner` renders it.
 */
import { t, tList, tn } from './i18n';
import type { RecoveryNotice } from './recovery';
import { systemFamilies } from './systemFamilies';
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
    const listed = (words: string[]) => tList(words, 'en');
    const text =
        scripts.size > 0
            ? t('{scripts} text', { scripts: listed([...scripts].map((name) => t(name))) })
            : '';
    const rest = listed([...(letters ? [t('letters')] : []), ...(symbols ? [t('symbols')] : [])]);
    if (text === '' || rest === '') return text || rest;
    return t('{text}, and {rest}', { text, rest });
}

const quoted = (names: readonly string[]): string => tList(names.map((name) => `“${name}”`), 'en');

/** The fonts for these characters that anybody may have for nothing. */
const free = (chars: string): string[] =>
    systemFamilies(chars).flatMap(
        (names) => names.findLast((name) => /^Noto (?!Sans CJK)/.test(name)) ?? [],
    );

/** The notice for the characters no font here has; none for no characters.
 *  Issue #907 - it takes a font file itself. */
export function missingFontNotice(chars: string): RecoveryNotice | undefined {
    const what = describeMissingText(chars);
    if (what === '') return undefined;
    const names = free(chars);
    const choose = t(
        'If you have a font file for it, choose it here. The editor keeps it in this browser for ' +
            'the next time.',
    );
    return {
        kind: 'missing-font',
        title: t('No font for the {what}', { what }),
        detail: t(
            'This document has {what}. No font for it is loaded, so it is shown as boxes; ' +
                'the text itself is kept and saved.',
            { what },
        ),
        action:
            names.length === 0
                ? choose
                : `${choose} ${tn(
                      names.length,
                      'A free font with these letters is {names}.',
                      'Free fonts with these letters are {names}.',
                      { names: quoted(names) },
                  )}`,
    };
}

const REFUSALS: Record<FontRefusal, (n: number, names: string) => string> = {
    Restricted: (n, names) =>
        tn(
            n,
            '{names}: the font does not allow use inside a document.',
            '{names}: the fonts do not allow use inside a document.',
            { names },
        ),
    Unreadable: (n, names) =>
        tn(
            n,
            '{names}: the font file is damaged or missing.',
            '{names}: the font files are damaged or missing.',
            { names },
        ),
};

/** Issue #1306 - the fonts inside the open document that are not used; none
 *  for none. */
export function refusedFontNotice(refused: readonly RefusedFont[]): RecoveryNotice | undefined {
    const n = refused.length;
    if (n === 0) return undefined;
    const lines = (Object.keys(REFUSALS) as FontRefusal[]).flatMap((reason) => {
        const names = refused.filter((f) => f.reason === reason).map((f) => f.family);
        return names.length > 0 ? [REFUSALS[reason](names.length, quoted(names))] : [];
    });
    return {
        kind: 'document-fonts',
        title: tn(
            n,
            'A font in this document cannot be used',
            '{n} fonts in this document cannot be used',
        ),
        detail: tn(
            n,
            'Text in it is shown in another font, so lines and pages may break elsewhere. ' +
                'The document itself is not changed.',
            'Text in them is shown in another font, so lines and pages may break elsewhere. ' +
                'The document itself is not changed.',
        ),
        lines,
        action: tn(
            n,
            'If you have the font file, add it with “Add a font…” at the end of the font list.',
            'If you have the font files, add them with “Add a font…” at the end of the font list.',
        ),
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
 *  (`FontRegistry.replaced()`); none for none. The bar takes their files;
 *  `askable`: the browser can be asked for the computer's fonts as well. */
export function replacedFontNotice(
    names: readonly string[],
    askable: boolean,
): RecoveryNotice | undefined {
    if (names.length === 0) return undefined;
    const more = names.length - NAMED;
    const shown = names.slice(0, NAMED).map((name) => `“${readable(name)}”`);
    const list = tList(more > 0 ? [...shown, t('{n} more', { n: more })] : shown, 'en');
    return {
        kind: 'replaced-fonts',
        title: t('This document uses {names}, shown with other fonts', { names: list }),
        detail: askable
            ? t(
                  'Lines and pages may break elsewhere. If this computer has the fonts, the ' +
                      'editor can use them; the browser asks you once, and the fonts stay on this ' +
                      'computer.',
              )
            : t('Lines and pages may break elsewhere.'),
        action: tn(
            names.length,
            'If you have the font file, choose it here. The editor keeps it in this browser for ' +
                'the next time.',
            'If you have the font files, choose them here. The editor keeps them in this browser ' +
                'for the next time.',
        ),
    };
}

/** Issue #1135 - the fonts the editor starts with and has not got
 *  (`FontRegistry.awaited()`); none for no names. */
export function awaitedFontNotice(names: readonly string[]): RecoveryNotice | undefined {
    if (names.length === 0) return undefined;
    const list = tList(
        names.map((name) => `“${name}”`),
        'en',
    );
    return {
        kind: 'awaited-font',
        title: tn(
            names.length,
            'The font {names} could not be loaded',
            'The fonts {names} could not be loaded',
            { names: list },
        ),
        detail: t(
            'Text is shown in another font for now, so lines and pages may break elsewhere. ' +
                'The document itself is not changed.',
        ),
        action: tn(
            names.length,
            'The editor keeps asking for the font. Check your internet connection.',
            'The editor keeps asking for the fonts. Check your internet connection.',
        ),
    };
}
