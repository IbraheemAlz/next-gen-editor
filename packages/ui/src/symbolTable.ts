/**
 * symbolTable - the characters Insert > Symbol and Insert > Emoji offer, and
 * the search over them (issues #851 / #863). Pure, unit-tested.
 *
 * The tables themselves are `symbols.json` and `emoji.json`. Every character
 * in them is drawn by a face the editor ships: two Rust tests
 * (`tools/harness-fonts/tests/{symbols,emoji}.rs`) lay each one out and fail
 * for one that would be invisible in the document.
 */
import { interfaceLanguage } from '@nge/core';
import emoji from './emoji.json';
import symbols from './symbols.json';

export interface SymbolEntry {
    readonly char: string;
    /** Its hex code points, each at least four digits, a space between. */
    readonly code: string;
    readonly name: string;
    /** Its Arabic name ([`symbolName`] chooses). */
    readonly ar: string;
    /** What its button says when the character itself paints nothing. */
    readonly label?: string | undefined;
    /** Further words the search finds it by. */
    readonly words?: string | undefined;
}

export interface SymbolGroup {
    readonly id: string;
    readonly name: string;
    readonly symbols: readonly SymbolEntry[];
}

export interface SymbolTable {
    /** Its own "Recently used" row (`recentSymbols.ts`). */
    readonly id: string;
    readonly groups: readonly SymbolGroup[];
    /** The entry for `char`; `undefined` when it is not offered. */
    of(char: string): SymbolEntry | undefined;
    /**
     * The symbols `query` finds: every word of it starts a word of one of the
     * names, English and Arabic (or of the further words). `U+20C1`, `20C1`
     * and the character itself find it too. Names that begin with what was
     * typed come first.
     */
    find(query: string): SymbolEntry[];
}

interface TableRow {
    code: string;
    name: string;
    ar: string;
    label?: string;
    words?: string;
}

interface TableFile {
    groups: { id: string; name: string; symbols: TableRow[] }[];
}

const entryOf = (row: TableRow): SymbolEntry => ({
    char: String.fromCodePoint(...row.code.split(' ').map((code) => Number.parseInt(code, 16))),
    code: row.code,
    name: row.name,
    ar: row.ar,
    label: row.label,
    words: row.words,
});

/** Letter case, accents, harakat, hamza forms and hyphens do not matter. */
const wordsOf = (text: string): string[] =>
    text
        .normalize('NFKD')
        .replace(/\p{M}/gu, '')
        .toLowerCase()
        .split(/[\s\u2010-\u2015-]+/u)
        .filter((word) => word !== '');

function symbolTable(id: string, file: TableFile): SymbolTable {
    const groups = file.groups.map((group) => ({
        id: group.id,
        name: group.name,
        symbols: group.symbols.map(entryOf),
    }));
    const all: readonly SymbolEntry[] = groups.flatMap((group) => group.symbols);
    const byChar = new Map(all.map((entry) => [entry.char, entry]));
    const searched = all.map((entry) => ({
        entry,
        name: wordsOf(entry.name),
        ar: wordsOf(entry.ar),
        words: wordsOf(`${entry.name} ${entry.ar} ${entry.words ?? ''}`),
    }));
    return {
        id,
        groups,
        of: (char) => byChar.get(char),
        find(query) {
            const typed = query.trim();
            if (typed === '') return [];
            const exact = byChar.get(typed);
            const code = /^(?:u\+)?([0-9a-f]{2,6})$/i
                .exec(typed)?.[1]
                ?.toUpperCase()
                .padStart(4, '0');
            const wanted = wordsOf(typed);
            const starts = (words: readonly string[]) => {
                const [first] = wanted;
                return first !== undefined && (words[0]?.startsWith(first) ?? false);
            };
            const found = searched.filter(
                ({ entry, words }) =>
                    entry === exact ||
                    entry.code === code ||
                    (wanted.length > 0 &&
                        wanted.every((want) => words.some((word) => word.startsWith(want)))),
            );
            const rank = ({ entry, name, ar }: (typeof searched)[number]) =>
                entry === exact || entry.code === code ? 0 : starts(name) || starts(ar) ? 1 : 2;
            return found.sort((a, b) => rank(a) - rank(b)).map(({ entry }) => entry);
        },
    };
}

export const SYMBOLS: SymbolTable = symbolTable('symbols', symbols);
export const EMOJI: SymbolTable = symbolTable('emoji', emoji);
/** Those that can stand alone as a sign: the bullet of a list. A space, a
 *  mark for the direction or an accent cannot. */
export const SIGNS: SymbolTable = symbolTable('symbols', {
    groups: symbols.groups.map((group) => ({
        ...group,
        symbols: group.symbols.filter((row: TableRow) => {
            const { char, label } = entryOf(row);
            return label === undefined && !/^\p{M}/u.test(char);
        }),
    })),
});

/** The symbol's name in the language of the interface. */
export const symbolName = (entry: SymbolEntry): string =>
    interfaceLanguage() === 'ar' ? entry.ar : entry.name;

/** What a symbol's button shows: a combining mark sits on a dotted circle. */
export const symbolFace = (entry: SymbolEntry): string =>
    entry.label ?? (/^\p{M}/u.test(entry.char) ? `\u25CC${entry.char}` : entry.char);

/** `U+20C1`, or `U+2764 U+FE0F` for a character of several. */
export const symbolCode = (entry: SymbolEntry): string =>
    entry.code
        .split(' ')
        .map((code) => `U+${code}`)
        .join(' ');

/** Symbols on one row of the picker. */
export const SYMBOL_COLUMNS = 10;

/**
 * The symbol an arrow / Home / End key moves to from number `at`, counted over
 * all `sections` (their lengths, each starting on a row of its own).
 * `undefined`: the key moves nowhere from here.
 */
export function moveInSymbols(
    sections: readonly number[],
    at: number,
    key: string,
    rtl: boolean,
): number | undefined {
    const rows: { start: number; length: number }[] = [];
    let total = 0;
    for (const length of sections) {
        for (let done = 0; done < length; done += SYMBOL_COLUMNS) {
            rows.push({
                start: total + done,
                length: Math.min(SYMBOL_COLUMNS, length - done),
            });
        }
        total += length;
    }
    const inside = (to: number) => (to >= 0 && to < total && to !== at ? to : undefined);
    const row = rows.findIndex((r) => at >= r.start && at < r.start + r.length);
    const vertical = (by: number) => {
        const from = rows[row];
        const to = rows[row + by];
        if (from === undefined || to === undefined) return undefined;
        return to.start + Math.min(at - from.start, to.length - 1);
    };
    switch (key) {
        case 'ArrowLeft':
            return inside(at + (rtl ? 1 : -1));
        case 'ArrowRight':
            return inside(at + (rtl ? -1 : 1));
        case 'ArrowUp':
            return vertical(-1);
        case 'ArrowDown':
            return vertical(1);
        case 'Home':
            return inside(0);
        case 'End':
            return inside(total - 1);
        default:
            return undefined;
    }
}
