/* Issue #678 - the document's Ctrl / Cmd shortcuts, and AltGr. */
import { describe, expect, it } from 'vitest';
import { editShortcut, type EditKeyEvent } from './edit-shortcuts';

const press = (
    code: string,
    key: string,
    mods: Partial<Omit<EditKeyEvent, 'getModifierState'>> & { altGraph?: boolean } = {},
): EditKeyEvent => {
    const { altGraph = false, ...rest } = mods;
    return {
        code,
        key,
        ctrlKey: false,
        metaKey: false,
        altKey: false,
        shiftKey: false,
        getModifierState: (k) => k === 'AltGraph' && altGraph,
        ...rest,
    };
};

const TABLE = [
    ['KeyA', 'a', false, 'select-all'],
    ['KeyZ', 'z', false, 'undo'],
    ['KeyZ', 'Z', true, 'redo'],
    ['KeyY', 'y', false, 'redo'],
    ['KeyV', 'V', true, 'paste-plain'],
    ['KeyK', 'k', false, 'link'],
    ['KeyB', 'b', false, 'Bold'],
    ['KeyI', 'i', false, 'Italic'],
    ['KeyU', 'u', false, 'Underline'],
] as const;

describe('editShortcut', () => {
    for (const [code, key, shiftKey, what] of TABLE) {
        it(`${shiftKey ? 'Shift+' : ''}${code}: ${what}, with Ctrl or Cmd only`, () => {
            expect(editShortcut(press(code, key, { ctrlKey: true, shiftKey }))).toBe(what);
            expect(editShortcut(press(code, key, { metaKey: true, shiftKey }))).toBe(what);
            expect(editShortcut(press(code, key, { shiftKey }))).toBeUndefined();
        });

        it(`${shiftKey ? 'Shift+' : ''}AltGr+${code} types its character`, () => {
            for (const mods of [
                { altGraph: true },
                { ctrlKey: true, altKey: true, altGraph: true },
                { ctrlKey: true, altKey: true },
            ]) {
                expect(editShortcut(press(code, 'ż', { ...mods, shiftKey }))).toBeUndefined();
            }
            /* A layout with nothing on AltGr there: still not the Ctrl
               shortcut (Word has other commands on Ctrl+Alt+letter). */
            expect(
                editShortcut(press(code, key, { ctrlKey: true, altKey: true, shiftKey })),
            ).toBeUndefined();
        });
    }

    it('matches the physical key: an Arabic layout has another letter there', () => {
        expect(editShortcut(press('KeyZ', 'ئ', { ctrlKey: true }))).toBe('undo');
        expect(editShortcut(press('KeyB', 'لا', { ctrlKey: true }))).toBe('Bold');
    });

    it('leaves the native clipboard keys and other chords alone', () => {
        for (const code of ['KeyC', 'KeyX', 'KeyV', 'KeyS', 'Digit1']) {
            expect(editShortcut(press(code, 'c', { ctrlKey: true })), code).toBeUndefined();
        }
        for (const code of ['KeyA', 'KeyB', 'KeyI', 'KeyU']) {
            expect(
                editShortcut(press(code, 'A', { ctrlKey: true, shiftKey: true })),
                code,
            ).toBeUndefined();
        }
    });

    it("keeps the Mac's Option+Shift+Cmd+V (Paste and Match Style)", () => {
        expect(
            editShortcut(press('KeyV', '◊', { metaKey: true, altKey: true, shiftKey: true })),
        ).toBe('paste-plain');
    });
});
