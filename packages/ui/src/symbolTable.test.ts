import { describe, expect, it } from 'vitest';
import { recentSymbols, RECENT_SYMBOLS, rememberSymbol } from './recentSymbols';
import {
    EMOJI,
    moveInSymbols,
    symbolCode,
    symbolFace,
    SYMBOLS,
    type SymbolEntry,
} from './symbolTable';

const all = SYMBOLS.groups.flatMap((group) => group.symbols);
const names = (found: readonly SymbolEntry[]) => found.map((entry) => entry.name);
const entry = (char: string): SymbolEntry => {
    const found = SYMBOLS.of(char);
    if (!found) throw new Error(`U+${char.codePointAt(0)?.toString(16)} is not offered`);
    return found;
};

describe('the symbol table', () => {
    it('has one entry per character and per name', () => {
        expect(new Set(all.map((s) => s.char)).size).toBe(all.length);
        expect(new Set(all.map((s) => s.name.toLowerCase())).size).toBe(all.length);
    });

    it('offers what the issue names', () => {
        /* © → ½ ﷼ ﷺ, em dash, non-breaking space, the Saudi riyal sign */
        for (const char of [
            '\u00A9', '\u2192', '\u00BD', '\uFDFC', '\uFDFA', '\u2014', '\u00A0', '\u20C1',
        ]) {
            expect(SYMBOLS.of(char), char).toBeDefined();
        }
    });

    it('shows a label for what paints nothing and a dotted circle under a mark', () => {
        expect(symbolFace(entry('\u00A0'))).toBe('NBSP');
        expect(symbolFace(entry('\u064E'))).toBe('\u25CC\u064E');
        expect(symbolFace(entry('\u2192'))).toBe('\u2192');
    });
});

describe('the emoji table', () => {
    const emoji = EMOJI.groups.flatMap((group) => group.symbols);

    it('has one entry per emoji and per name', () => {
        expect(new Set(emoji.map((s) => s.char)).size).toBe(emoji.length);
        expect(new Set(emoji.map((s) => s.name.toLowerCase())).size).toBe(emoji.length);
    });

    it('holds an emoji of several code points as one, and finds it by name', () => {
        const heart = EMOJI.of('\u2764\uFE0F');
        expect(heart?.name).toBe('Red heart');
        expect(heart && symbolCode(heart)).toBe('U+2764 U+FE0F');
        expect(names(EMOJI.find('red he'))).toEqual(['Red heart']);
        expect(names(EMOJI.find('laugh'))).toContain('Face with tears of joy');
        expect(names(EMOJI.find('1f600'))).toEqual(['Grinning face']);
    });
});

describe('the search', () => {
    it('finds by the start of every word, names first', () => {
        expect(names(SYMBOLS.find('em d'))).toEqual(['Em dash']);
        expect(names(SYMBOLS.find('RIYAL'))).toEqual(['Saudi riyal sign', 'Rial sign']);
        expect(names(SYMBOLS.find('em'))[0]).toBe('Em dash');
        expect(SYMBOLS.find('zzz')).toEqual([]);
        expect(SYMBOLS.find('   ')).toEqual([]);
    });

    it('finds a hyphenated name typed with or without the hyphen', () => {
        expect(names(SYMBOLS.find('non breaking space'))[0]).toBe('Non-breaking space');
        expect(names(SYMBOLS.find('non-breaking space'))[0]).toBe('Non-breaking space');
    });

    it('finds by code, by the character itself and by a fraction', () => {
        expect(names(SYMBOLS.find('u+20c1'))).toEqual(['Saudi riyal sign']);
        expect(names(SYMBOLS.find('20C1'))).toEqual(['Saudi riyal sign']);
        expect(names(SYMBOLS.find('\u2192'))).toEqual(['Rightwards arrow']);
        expect(names(SYMBOLS.find('1/2'))).toEqual(['One half']);
    });

    it('finds the honorifics by their Arabic words, with or without harakat', () => {
        expect(names(SYMBOLS.find('صلى الله عليه وسلم'))).toEqual(['Sallallahu alayhi wa sallam']);
        expect(names(SYMBOLS.find('صَلَّى'))).toEqual(['Sallallahu alayhi wa sallam']);
    });
});

describe('moveInSymbols', () => {
    /* A row of 3, then 12: rows 0-2 | 3-12 | 13-14. */
    const sections = [3, 12];
    const move = (at: number, key: string, rtl = false) => moveInSymbols(sections, at, key, rtl);

    it('walks the symbols in order and stops at the ends', () => {
        expect(move(2, 'ArrowRight')).toBe(3);
        expect(move(0, 'ArrowLeft')).toBeUndefined();
        expect(move(14, 'ArrowRight')).toBeUndefined();
        expect(move(5, 'Home')).toBe(0);
        expect(move(5, 'End')).toBe(14);
    });

    it('mirrors left and right in a right-to-left page', () => {
        expect(move(2, 'ArrowLeft', true)).toBe(3);
        expect(move(2, 'ArrowRight', true)).toBe(1);
    });

    it('keeps the column over rows of different lengths', () => {
        expect(move(1, 'ArrowDown')).toBe(4);
        expect(move(4, 'ArrowUp')).toBe(1);
        expect(move(9, 'ArrowUp')).toBe(2);
        expect(move(9, 'ArrowDown')).toBe(14);
        expect(move(1, 'ArrowUp')).toBeUndefined();
        expect(move(13, 'ArrowDown')).toBeUndefined();
    });
});

describe('recently used symbols', () => {
    const store = (initial?: string) => {
        const kept = new Map<string, string>();
        if (initial !== undefined) kept.set('nge.recent-symbols', initial);
        return {
            getItem: (key: string) => kept.get(key) ?? null,
            setItem: (key: string, value: string) => void kept.set(key, value),
        };
    };

    it('keeps the newest first, each once, one row of them', () => {
        const s = store();
        const used = all.slice(0, RECENT_SYMBOLS + 3);
        for (const symbol of used) rememberSymbol(SYMBOLS, symbol, s);
        rememberSymbol(SYMBOLS, used[5]!, s);
        const recent = recentSymbols(SYMBOLS, s);
        expect(recent).toHaveLength(RECENT_SYMBOLS);
        expect(recent[0]).toBe(used[5]);
        expect(recent.filter((symbol) => symbol === used[5])).toHaveLength(1);
    });

    it('keeps the emoji apart from the symbols', () => {
        const s = store();
        rememberSymbol(EMOJI, EMOJI.of('\u{1F600}')!, s);
        expect(names(recentSymbols(EMOJI, s))).toEqual(['Grinning face']);
        expect(recentSymbols(SYMBOLS, s)).toEqual([]);
    });

    it('drops what the picker does not offer and survives a broken store', () => {
        expect(recentSymbols(SYMBOLS, store('["\\u2192","\\u2713",7,null]'))).toEqual([entry('\u2192')]);
        expect(recentSymbols(SYMBOLS, store('not json'))).toEqual([]);
        expect(recentSymbols(SYMBOLS, store('{"a":1}'))).toEqual([]);
        expect(recentSymbols(SYMBOLS, undefined)).toEqual([]);
        const full = {
            getItem: () => null,
            setItem: () => {
                throw new Error('QuotaExceededError');
            },
        };
        expect(() => rememberSymbol(SYMBOLS, entry('\u2192'), full)).not.toThrow();
    });
});
