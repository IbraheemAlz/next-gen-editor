/**
 * symbolTable - the characters Insert > Symbol offers, and the search over
 * them (issue #851). Pure, unit-tested.
 *
 * The table itself is `symbols.json`. Every character in it is drawn by a
 * face the editor ships, in Latin and in Arabic text: a Rust test
 * (`tools/harness-fonts/tests/symbols.rs`) lays each one out and fails for
 * one that would be invisible in the document.
 */
import table from './symbols.json';

export interface SymbolEntry {
    readonly char: string;
    /** Hex code point, at least four digits. */
    readonly code: string;
    readonly name: string;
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

interface TableRow {
    code: string;
    name: string;
    label?: string;
    words?: string;
}

const entryOf = (row: TableRow): SymbolEntry => ({
    char: String.fromCodePoint(Number.parseInt(row.code, 16)),
    code: row.code,
    name: row.name,
    label: row.label,
    words: row.words,
});

export const SYMBOL_GROUPS: readonly SymbolGroup[] = table.groups.map((group) => ({
    id: group.id,
    name: group.name,
    symbols: (group.symbols as TableRow[]).map(entryOf),
}));

const ALL: readonly SymbolEntry[] = SYMBOL_GROUPS.flatMap((group) => group.symbols);
const BY_CHAR = new Map(ALL.map((entry) => [entry.char, entry]));

/** The table's entry for `char`; `undefined` when it is not offered. */
export const symbolOf = (char: string): SymbolEntry | undefined => BY_CHAR.get(char);

/** What a symbol's button shows: a combining mark sits on a dotted circle. */
export const symbolFace = (entry: SymbolEntry): string =>
    entry.label ?? (/^\p{M}/u.test(entry.char) ? `\u25CC${entry.char}` : entry.char);

/** Letter case, accents, harakat, hamza forms and hyphens do not matter. */
const wordsOf = (text: string): string[] =>
    text
        .normalize('NFKD')
        .replace(/\p{M}/gu, '')
        .toLowerCase()
        .split(/[\s\u2010-\u2015-]+/u)
        .filter((word) => word !== '');

const SEARCHED = ALL.map((entry) => ({
    entry,
    name: wordsOf(entry.name),
    words: wordsOf(`${entry.name} ${entry.words ?? ''}`),
}));

/**
 * The symbols `query` finds: every word of it starts a word of the name (or of
 * the further words). `U+20C1`, `20C1` and the character itself find it too.
 * Names that begin with what was typed come first.
 */
export function findSymbols(query: string): SymbolEntry[] {
    const typed = query.trim();
    if (typed === '') return [];
    const exact = symbolOf(typed);
    const code = /^(?:u\+)?([0-9a-f]{2,6})$/i.exec(typed)?.[1]?.toUpperCase().padStart(4, '0');
    const wanted = wordsOf(typed);
    const starts = (words: readonly string[]) => {
        const [first] = wanted;
        return first !== undefined && (words[0]?.startsWith(first) ?? false);
    };
    const found = SEARCHED.filter(
        ({ entry, words }) =>
            entry === exact ||
            entry.code === code ||
            (wanted.length > 0 &&
                wanted.every((want) => words.some((word) => word.startsWith(want)))),
    );
    const rank = ({ entry, name }: (typeof SEARCHED)[number]) =>
        entry === exact || entry.code === code ? 0 : starts(name) ? 1 : 2;
    return found.sort((a, b) => rank(a) - rank(b)).map(({ entry }) => entry);
}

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
