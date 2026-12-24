/* Issue #1187 - the list of the keys: whole, and in both languages. Whether each
 * key does what it says is `ts/src/key-list.test.ts` and `ts/e2e/key-list.spec.ts`. */
import { afterEach, describe, expect, it } from 'vitest';
import { FORMAT_SHORTCUT_IDS, setInterfaceLanguage, t } from '@nge/core';
import { keyGroups, keyLabels } from './keyList';

const rows = (apple: boolean) => keyGroups(apple).flatMap((group) => group.rows);

describe('keyGroups', () => {
    afterEach(() => setInterfaceLanguage('en'));

    it('says each thing once, with a key', () => {
        for (const apple of [false, true]) {
            const labels = rows(apple).map((row) => row.label);
            expect(new Set(labels).size).toBe(labels.length);
            expect(labels.length).toBeGreaterThan(FORMAT_SHORTCUT_IDS.length);
            expect(rows(apple).filter((row) => row.keys.length === 0)).toEqual([]);
        }
    });

    it('has Arabic words for all of it', () => {
        setInterfaceLanguage('ar');
        const english = keyGroups(false).flatMap((group) => [
            group.title,
            ...(group.note === undefined ? [] : [group.note]),
            ...group.rows.map((row) => row.label),
        ]);
        expect(english.filter((text) => t(text) === text)).toEqual([]);
    });

    it('writes a key as the keyboard has it', () => {
        const of = (label: string, apple: boolean) =>
            keyLabels(rows(apple).find((row) => row.label === label)!.keys, apple);
        expect(of('Page break', false)).toEqual(['Ctrl+Enter']);
        expect(of('Redo', false)).toEqual(['Ctrl+Y', 'Ctrl+Shift+Z']);
        expect(of('Save as…', false)).toEqual(['Ctrl+Shift+S', 'F12']);
        expect(of('Menu of the page', false)).toEqual(['Shift+F10', 'Menu']);
        expect(of('By a word', false)).toEqual(['Ctrl+←', 'Ctrl+→']);
        expect(of('Paste as text only', true)).toEqual(['⇧⌘V', '⌥⇧⌘V']);
        expect(of('Strikethrough', true)).toEqual(['⇧⌘X']);
        expect(of('Replace', true), 'Cmd+H hides the window').toEqual(['⌃H']);
        expect(of('Menu of the page', true)).toEqual(['⇧F10']);
    });
});
