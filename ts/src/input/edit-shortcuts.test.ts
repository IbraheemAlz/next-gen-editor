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
    ['KeyB', 'b', false, { type: 'TOGGLE_FORMATTING', attr: 'Bold' }],
    ['KeyI', 'i', false, { type: 'TOGGLE_FORMATTING', attr: 'Italic' }],
    ['KeyU', 'u', false, { type: 'TOGGLE_FORMATTING', attr: 'Underline' }],
    /* Issue #848 - the formatting table is behind the same question. */
    ['KeyD', 'd', false, 'font-dialog'],
    ['KeyE', 'e', false, { type: 'FORMAT_SELECTION', op: 'AlignCenter' }],
    ['KeyA', 'A', true, { type: 'TOGGLE_FORMATTING', attr: 'Caps' }],
] as const;

describe('editShortcut', () => {
    for (const [code, key, shiftKey, what] of TABLE) {
        const name = typeof what === 'string' ? what : JSON.stringify(what);
        it(`${shiftKey ? 'Shift+' : ''}${code}: ${name}, with Ctrl or Cmd only`, () => {
            expect(editShortcut(press(code, key, { ctrlKey: true, shiftKey }))).toEqual(what);
            expect(editShortcut(press(code, key, { metaKey: true, shiftKey }))).toEqual(what);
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
        expect(editShortcut(press('KeyB', 'لا', { ctrlKey: true }))).toEqual({
            type: 'TOGGLE_FORMATTING',
            attr: 'Bold',
        });
    });

    it('leaves the native clipboard keys and other chords alone', () => {
        for (const code of ['KeyC', 'KeyX', 'KeyV', 'KeyS', 'KeyF', 'KeyH', 'KeyP']) {
            expect(editShortcut(press(code, 'c', { ctrlKey: true })), code).toBeUndefined();
        }
        for (const code of ['KeyB', 'KeyI', 'KeyU', 'KeyE']) {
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
