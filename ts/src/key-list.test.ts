/* Issue #1187 - the list of the keys says what the keys do: every press there is
 * goes through the handlers that decide by a table, and through the list. One
 * that does something and is not listed, or is listed and does nothing, is named.
 * What the page itself answers (arrows, Tab, F9 ...) is pressed in
 * `ts/e2e/key-list.spec.ts`. */
import { describe, expect, it, vi } from 'vitest';
import { chordLabel, headingShortcut, type KeyChord } from '@nge/core';
import { fileShortcut } from '../../packages/ui/src/fileShortcuts';
import { keyGroups } from '../../packages/ui/src/keyList';
import { paneKey } from '../../packages/ui/src/navigationModel';
import { editShortcut } from './input/edit-shortcuts';

const LETTERS = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'].map((letter) => `Key${letter}`);
/** A US keyboard: what the key types, with and without Shift. */
const SIGNS: Record<string, string> = {
    ...Object.fromEntries([...')!@#$%^&*('].map((sign, i) => [`Digit${i}`, `${i}${sign}`])),
    Equal: '=+',
    Minus: '-_',
    Slash: '/?',
    Period: '.>',
    Comma: ',<',
    BracketLeft: '[{',
    BracketRight: ']}',
    Semicolon: ';:',
    Quote: `'"`,
    Backquote: '`~',
    Backslash: '\\|',
    Space: '  ',
};
const NAMED = [
    ...Array.from({ length: 12 }, (_, i) => `F${i + 1}`),
    ...['Enter', 'NumpadEnter', 'Tab', 'Escape', 'Backspace', 'Delete', 'Home', 'End'],
    ...['PageUp', 'PageDown', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'ContextMenu'],
];
const MODS = {
    other: ['none', 'alt', 'shift', 'ctrl', 'ctrl-shift', 'ctrl-alt', 'alt-shift'],
    apple: ['none', 'alt', 'shift', 'ctrl', 'ctrl-shift', 'ctrl-alt', 'alt-shift', 'cmd-alt-shift'],
} as const;

const press = (mods: string, code: string, apple: boolean) => {
    const shiftKey = mods.includes('shift');
    const signs = SIGNS[code];
    return {
        code,
        key: LETTERS.includes(code)
            ? shiftKey
                ? code[3]!
                : code[3]!.toLowerCase()
            : signs !== undefined
              ? signs[shiftKey ? 1 : 0]!
              : code.replace('Numpad', ''),
        shiftKey,
        altKey: mods.includes('alt'),
        ctrlKey: !apple && mods.includes('ctrl'),
        metaKey: apple && /ctrl|cmd/.test(mods),
    };
};

/** Listed, and answered by the page or the browser: the spec presses them. */
const IN_THE_PAGE = new Set([
    ...['Cut', 'Copy', 'Paste', 'Menu of the page', 'Line break', 'This list'],
    ...['Delete the word before the caret', 'Delete the word after the caret'],
    ...['Update the fields', 'Show or hide the field codes', 'To the ribbon and back'],
    'Show only the tabs of the ribbon, or all of it',
    'To a note and back',
    ...['Open the list of a content control', 'Close a box, or leave a header, note or text box'],
]);
const PAGE_GROUPS = new Set(['Move the caret', 'Lists and tables', 'A selected picture or shape']);

/* Issue #1267: Ctrl and a Shift key alone, `direction-keys.spec.ts`. */
it('names the keys for the direction to those who write from right to left, not on a Mac', () => {
    const directions = (apple: boolean, fromTheRight: boolean): string[] =>
        keyGroups(apple, fromTheRight)
            .flatMap((group) => group.rows)
            .filter((row) => /^(Right|Left) to /.test(row.label))
            .flatMap((row) => row.keys.map((keys) => `${row.label}: ${chordLabel(keys, apple)}`));
    expect(directions(false, true)).toEqual([
        'Right to left: Ctrl+Right Shift',
        'Left to right: Ctrl+Left Shift',
    ]);
    expect([...directions(false, false), ...directions(true, true)]).toEqual([]);
});

for (const apple of [false, true]) {
    describe(`the list and the handlers, ${apple ? 'on a Mac' : 'elsewhere'}`, () => {
        const answered = new Map<string, string>();
        /* The handlers ask the browser which system this is. */
        vi.stubGlobal('navigator', { platform: apple ? 'MacIntel' : 'Linux x86_64' });
        for (const mods of apple ? MODS.apple : MODS.other) {
            for (const code of [...LETTERS, ...Object.keys(SIGNS), ...NAMED]) {
                const e = press(mods, code, apple);
                const does =
                    fileShortcut(e) ??
                    paneKey(e, false) ??
                    headingShortcut(e) ??
                    editShortcut(e);
                if (does === undefined) continue;
                answered.set(
                    chordLabel([mods, code] as unknown as KeyChord, apple),
                    typeof does === 'string' ? does : JSON.stringify(does),
                );
            }
        }
        vi.unstubAllGlobals();
        const listed = new Map(
            keyGroups(apple)
                .filter((group) => !PAGE_GROUPS.has(group.title))
                .flatMap((group) => group.rows)
                .filter((row) => !IN_THE_PAGE.has(row.label))
                .flatMap((row) => row.keys.map((keys) => [chordLabel(keys, apple), row.label])),
        );

        it('lists no key that does nothing', () => {
            expect([...listed].filter(([keys]) => !answered.has(keys))).toEqual([]);
        });

        it('lists every key that does something', () => {
            /* The browser opens a private window on Ctrl+Shift+N. */
            const kept = chordLabel(['ctrl-shift', 'KeyN'], apple);
            expect(
                [...answered].filter(([keys]) => !listed.has(keys) && keys !== kept),
            ).toEqual([]);
        });
    });
}
