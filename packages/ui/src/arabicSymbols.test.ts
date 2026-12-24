import { setInterfaceLanguage, t } from '@nge/core';
import { afterEach, describe, expect, it } from 'vitest';
import { EMOJI, symbolName, SYMBOLS, type SymbolEntry } from './symbolTable';

/** Issue #454: Insert > Symbol and Insert > Emoji in the Arabic interface. */
const TABLES = [
    ['symbols', SYMBOLS, 'em dash'],
    ['emoji', EMOJI, 'thumbs up'],
] as const;

const names = (found: readonly SymbolEntry[]) => found.map((entry) => entry.name);
const ARABIC = /[\u0621-\u064A]/u;

afterEach(() => setInterfaceLanguage('en'));

describe.each(TABLES)('the Arabic names of the %s', (_, table, example) => {
    const all = table.groups.flatMap((group) => group.symbols);

    it('are Arabic, one for each, none twice', () => {
        for (const entry of all) expect(entry.ar, entry.name).toMatch(ARABIC);
        expect(new Set(all.map((entry) => entry.ar)).size).toBe(all.length);
    });

    it('stand under groups with an Arabic name', () => {
        setInterfaceLanguage('ar');
        for (const group of table.groups) expect(t(group.name)).toMatch(ARABIC);
    });

    it('are what the search box gives as an example, and the search finds it', () => {
        setInterfaceLanguage('ar');
        expect(t(example)).toMatch(ARABIC);
        expect(names(table.find(t(example)))).toEqual(names(table.find(example)));
    });
});

describe('a symbol', () => {
    it('is called by its name in the language of the interface', () => {
        const dash = SYMBOLS.of('\u2014')!;
        expect(symbolName(dash)).toBe('Em dash');
        setInterfaceLanguage('ar');
        expect(symbolName(dash)).toBe('شرطة طويلة');
    });

    it('is found by either name whatever the language', () => {
        expect(names(EMOJI.find('قلب أحمر'))).toEqual(['Red heart']);
        expect(names(SYMBOLS.find('الريال السعودي'))).toEqual(['Saudi riyal sign']);
        setInterfaceLanguage('ar');
        expect(names(EMOJI.find('red heart'))).toEqual(['Red heart']);
    });
});
