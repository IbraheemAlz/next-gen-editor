/**
 * The language a voice needs for the text of the document, by its letters
 * (issue #1324): English for Latin ones, Arabic for Arabic ones, and for those
 * of any other script the language most text in it is in, which the browser
 * knows. Where the document names another one for the same letters, French or
 * Persian, the engine says so (issue #1362) and that one is taken; a name for
 * other letters than these is wrong and says nothing.
 */

/** As the `lang` of an element. */
export type TextLanguage = string;

export interface LanguageRun {
    readonly text: string;
    /** `undefined`: no letters, a number or a sign is read like what is
     *  around it. */
    readonly lang: TextLanguage | undefined;
    /** Its letters run from right to left. */
    readonly rtl?: boolean;
}

/** The letters of Chinese, Japanese and Korean, which stand in one text. */
const EAST_ASIAN = 'Hani';
/** Kinds of letters, by the names of their scripts (ISO 15924). */
const KINDS: readonly string[] = [
    ...'Latn Arab Hebr Grek Cyrl Armn Geor Deva Beng Guru Gujr Orya Taml Telu'.split(' '),
    ...'Knda Mlym Sinh Thai Laoo Khmr Mymr Tibt Ethi Thaa Syrc Mong'.split(' '),
    EAST_ASIAN,
];
const RIGHT_TO_LEFT = /^(Arab|Hebr|Thaa|Syrc)$/;

const LETTER = /\p{L}/u;
const JAPANESE = /[\p{Script=Hira}\p{Script=Kana}]/u;
const KOREAN = /\p{Script=Hang}/u;

function remembered<K, T>(make: (key: K) => T): (key: K) => T {
    const made = new Map<K, T>();
    return (key) => {
        if (!made.has(key)) made.set(key, make(key));
        return made.get(key)!;
    };
}

const lettersOf = remembered((kind: string) =>
    kind === EAST_ASIAN
        ? /[\p{Script=Hani}\p{Script=Hira}\p{Script=Kana}\p{Script=Hang}]/u
        : new RegExp(`\\p{Script=${kind}}`, 'u'),
);

/** What each character was found to be: 0 is not known yet, 1 no letter, or
 *  none of a kind there is, and `n + 2` a letter of `KINDS[n]`. */
const found = new Uint8Array(0x10000);

/** The kind of the letter at `at`, as its place in {@link KINDS}; -1: none. */
function kindAt(text: string, at: number): number {
    const unit = text.charCodeAt(at);
    const known = found[unit];
    if (known) return known - 2;
    const char = String.fromCodePoint(text.codePointAt(at)!);
    const kind = LETTER.test(char) ? KINDS.findIndex((k) => lettersOf(k).test(char)) : -1;
    /* The first half of a pair says nothing yet. */
    if (char.length === 1) found[unit] = kind + 2;
    return kind;
}

/** A language tag: the kind of letters it is written in, and its short form
 *  (`fr-FR` is `fr`, `fr-CA` stays). `null`: it is no language. */
const languageTag = remembered((tag: string) => {
    try {
        const whole = new Intl.Locale(tag).maximize();
        const eastAsian = /^(Jpan|Kore|Han[ist])$/.test(whole.script ?? '');
        return { kind: eastAsian ? EAST_ASIAN : whole.script, lang: whole.minimize().toString() };
    } catch {
        return null;
    }
});

/** The language of the letters of `kind` in `text`. */
function languageFor(kind: string, text: string, named: readonly string[]): TextLanguage | undefined {
    const own = named.map(languageTag).find((language) => language?.kind === kind);
    if (own) return own.lang;
    /* The two of most documents: asking the browser takes a while at first. */
    if (kind === 'Latn') return 'en';
    if (kind === 'Arab') return 'ar';
    if (kind !== EAST_ASIAN) return languageTag(`und-${kind}`)?.lang;
    return JAPANESE.test(text) ? 'ja' : KOREAN.test(text) ? 'ko' : 'zh';
}

/** `text`, cut where its language changes; signs and numbers stay with the
 *  letters in front of them. `named`: the languages the document names for it,
 *  where its letters do not tell them. */
export function byLanguage(text: string, named: readonly string[] = []): readonly LanguageRun[] {
    const runs: LanguageRun[] = [];
    let from = 0;
    let kind = -1;
    const cut = (to: number): void => {
        const piece = text.slice(from, to);
        from = to;
        if (kind < 0) {
            runs.push({ text: piece, lang: undefined });
            return;
        }
        const lang = languageFor(KINDS[kind]!, text, named);
        runs.push({ text: piece, lang, rtl: RIGHT_TO_LEFT.test(KINDS[kind]!) });
    };
    for (let at = 0; at < text.length; at++) {
        const now = kindAt(text, at);
        if (now < 0 || now === kind) continue;
        if (kind >= 0) cut(at);
        kind = now;
    }
    if (from < text.length) cut(text.length);
    return runs;
}

/** The language of the first letter of `text`. */
export function languageOf(text: string, named?: readonly string[]): TextLanguage | undefined {
    return byLanguage(text, named)[0]?.lang;
}

/** What a paragraph is read in: a right-to-left one in the language of its first
 *  right-to-left letter, in Arabic when it has no letter at all (a number, a
 *  date); else the language of its first letter. */
export function languageOfParagraph(runs: readonly LanguageRun[], rtl: boolean): TextLanguage | undefined {
    const first = runs.find((run) => run.lang !== undefined);
    if (!rtl) return first?.lang;
    const own = runs.find((run) => run.rtl) ?? first;
    return own || runs.some(({ text }) => LETTER.test(text)) ? own?.lang : 'ar';
}
