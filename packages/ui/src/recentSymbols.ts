/**
 * recentSymbols - the "Recently used" row of Insert > Symbol (issue #851),
 * kept in `localStorage` across documents and sessions.
 *
 * Storage is a convenience here: a browser that refuses it (private mode, a
 * full quota, blocked site data) or holds something unreadable just has no
 * recent symbols. Only characters the picker still offers are kept.
 */
import { SYMBOL_COLUMNS, symbolOf, type SymbolEntry } from './symbolTable';

const KEY = 'nge.recent-symbols';

/** One row. */
export const RECENT_SYMBOLS = SYMBOL_COLUMNS;

type Store = Pick<Storage, 'getItem' | 'setItem'>;

/* Reading `localStorage` itself throws when site data is blocked. */
const browserStore = (): Store | undefined => {
    try {
        return globalThis.localStorage;
    } catch {
        return undefined;
    }
};

/** The symbols used last, newest first. */
export function recentSymbols(store: Store | undefined = browserStore()): SymbolEntry[] {
    let saved: unknown;
    try {
        saved = JSON.parse(store?.getItem(KEY) ?? '[]');
    } catch {
        return [];
    }
    if (!Array.isArray(saved)) return [];
    const known = saved
        .map((char: unknown) => (typeof char === 'string' ? symbolOf(char) : undefined))
        .filter((entry) => entry !== undefined);
    return [...new Set(known)].slice(0, RECENT_SYMBOLS);
}

/** `used` was inserted: it moves to the front. */
export function rememberSymbol(
    used: SymbolEntry,
    store: Store | undefined = browserStore(),
): void {
    const chars = [used, ...recentSymbols(store).filter((entry) => entry !== used)]
        .slice(0, RECENT_SYMBOLS)
        .map((entry) => entry.char);
    try {
        store?.setItem(KEY, JSON.stringify(chars));
    } catch {
        /* Not kept: the picker works without it. */
    }
}
