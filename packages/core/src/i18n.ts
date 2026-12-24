/**
 * The words of the interface (issue #454): `t('Insert table')`.
 *
 * The ENGLISH TEXT is the key. A source reads as the interface does, and what
 * nobody has translated yet shows its English. `arabic.ts` holds the other
 * half; `ts/src/interface-words.test.ts` lists what is missing there, and what
 * is shown without coming through here.
 *
 * Everything here reads ONE signal, so a switch redraws the words in place.
 * That is why a text is translated where it is DRAWN (`t(row.label)`): a table
 * of labels is made once, before anybody chooses a language.
 */
import { createSignal, type Accessor, type JSX } from 'solid-js';
import { ARABIC, ENGINE_ARABIC, type ArabicPlural } from './arabic';

export type InterfaceLanguage = 'en' | 'ar';

/** What stands in the `{places}` of a text. */
export type TextValues = Readonly<Record<string, string | number>>;

const [language, setLanguage] = createSignal<InterfaceLanguage>('en');

/** The language the interface is in: English until a host says otherwise. */
export const interfaceLanguage: Accessor<InterfaceLanguage> = language;

export function setInterfaceLanguage(next: InterfaceLanguage): void {
    setLanguage(next);
}

/** The side the interface begins at. Words of the document, and everything
 *  measured on the page, have a direction of their own. */
export function interfaceDirection(): 'ltr' | 'rtl' {
    return language() === 'ar' ? 'rtl' : 'ltr';
}

/** For `Intl`: the browser's own variety of the interface's language, always
 *  with the digits 0-9 and the Gregorian calendar, as Word for the web shows
 *  them. `undefined`: the browser's own settings. */
export function interfaceLocale(): string | undefined {
    if (language() === 'en') return undefined;
    const own = globalThis.navigator?.languages?.find((tag) => /^ar\b/i.test(tag));
    return new Intl.Locale(own ?? 'ar', { calendar: 'gregory', numberingSystem: 'latn' }).toString();
}

const PLACE = /\{(\w+)\}/g;

function filled(
    text: string,
    values: TextValues,
    written: (value: string | number) => string,
): string {
    return text.replace(PLACE, (place, name: string) => {
        const value = values[name];
        return value === undefined ? place : written(value);
    });
}

/** Arabic words (no other letters among them), plain numbers and what is
 *  isolated already need nothing around them. */
const READS_IN_PLACE =
    /^(?:|\d[\d.,]*|\u2068.*\u2069|(?=.*\p{Script=Arabic})(?:\P{L}|\p{Script=Arabic})*)$/su;

/** A value inside an Arabic sentence keeps its own order: `report.docx` or
 *  `-3` would else take the signs next to it along (U+2068 / U+2069). */
function isolated(value: string | number): string {
    const text = String(value);
    return READS_IN_PLACE.test(text) ? text : `\u2068${text}\u2069`;
}

const arabicPlurals = new Intl.PluralRules('ar');

/** The form of `entry` for `n` things; a text without forms is its own. */
function formFor(entry: string | ArabicPlural, n: number): string {
    if (typeof entry === 'string') return entry;
    return entry[arabicPlurals.select(n)] ?? entry.other;
}

/** `english` in the language of the interface, its `{places}` filled in. */
export function t(english: string, values?: TextValues): string {
    if (language() === 'en') return values ? filled(english, values, String) : english;
    const entry = ARABIC[english];
    if (entry === undefined) return values ? filled(english, values, String) : english;
    const text = formFor(entry, Number(values?.['n'] ?? 1));
    return values ? filled(text, values, isolated) : text;
}

/** A text about `n` things: `tn(count, '1 page', '{n} pages')`. The Arabic
 *  table has its forms under the second one; what is said of ONE thing may have
 *  an entry of its own. `values.n` is how the number is written, when that is
 *  not plain digits. */
export function tn(n: number, one: string, other: string, values?: TextValues): string {
    const all = { n, ...values };
    if (language() === 'en') return filled(n === 1 ? one : other, all, String);
    const entry = (n === 1 ? ARABIC[one] : undefined) ?? ARABIC[other];
    if (entry === undefined) return filled(n === 1 ? one : other, all, String);
    return filled(formFor(entry, n), all, isolated);
}

/** `a, b and c`, inside a sentence. */
export function tList(words: Iterable<string>, english = 'en-GB'): string {
    return new Intl.ListFormat(language() === 'en' ? english : 'ar').format(words);
}

/** A sentence with elements in its `{places}`, ready to draw. */
export function tParts(
    english: string,
    parts: Readonly<Record<string, JSX.Element>>,
): JSX.Element[] {
    return t(english)
        .split(/(\{\w+\})/)
        .filter((piece) => piece !== '')
        .map((piece) => {
            const name = piece.startsWith('{') ? piece.slice(1, -1) : '';
            return name in parts ? parts[name] : piece;
        });
}

/** The sentences of the engine with something in them, as patterns. */
const enginePatterns = Object.keys(ENGINE_ARABIC)
    .filter((key) => key.includes('{'))
    .map((key) => ({
        entry: ENGINE_ARABIC[key]!,
        names: [...key.matchAll(PLACE)].map((place) => place[1]!),
        pattern: new RegExp(
            `^${key
                .split(PLACE)
                .map((piece, i) => {
                    if (i % 2 === 0) return piece.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
                    return piece === 'n' ? '(\\d+)' : '(.*)';
                })
                .join('')}$`,
            's',
        ),
    }));

/** A sentence of the engine (its refusals and announcements are English), a
 *  name it gives (Heading 1), or a text of ours that is only known as one.
 *  What stands in a sentence is the engine's word too; only a `{name}` is
 *  somebody else's and stays as it is. */
export function tEngine(said: string): string {
    if (language() === 'en') return said;
    const whole = ENGINE_ARABIC[said] ?? ARABIC[said];
    if (whole !== undefined) return formFor(whole, 1);
    for (const { entry, names, pattern } of enginePatterns) {
        const found = pattern.exec(said);
        if (!found) continue;
        const values = Object.fromEntries(
            names.map((name, i) => [name, name === 'name' ? found[i + 1]! : tEngine(found[i + 1]!)]),
        );
        return filled(formFor(entry, Number(values['n'] ?? 1)), values, isolated);
    }
    return said;
}

/** What an `ERROR` of the engine says. The name of its command in front
 *  (`OpenDocument: …`) goes where there are other words for the rest. */
export function tError(message: string): string {
    const bare = message.replace(/^[A-Za-z][A-Za-z0-9]*: /, '');
    const said = tEngine(bare);
    return said === bare ? message : said;
}
