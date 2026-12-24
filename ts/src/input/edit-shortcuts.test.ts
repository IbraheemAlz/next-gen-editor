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

/** The keys above that mean something with Ctrl+Alt too (#1322, #1380). */
const WITH_ALT: Readonly<Record<string, unknown>> = {
    KeyZ: 'screen-reader',
    KeyD: { type: 'INSERT_ENDNOTE' },
};

describe('editShortcut', () => {
    it('Ctrl+Alt+5 selects a picture; a layout with a letter there types it (#1453)', () => {
        const alt = { ctrlKey: true, altKey: true };
        expect(editShortcut(press('Digit5', '5', alt))).toBe('select-picture');
        expect(editShortcut(press('Digit5', '(', alt)), 'French').toBe('select-picture');
        expect(editShortcut(press('Digit5', '٥', alt)), 'Arabic').toBe('select-picture');
        expect(editShortcut(press('Digit5', '€', alt)), 'AltGr, US international').toBeUndefined();
        for (const mods of [{}, { altKey: true }, { ...alt, shiftKey: true }]) {
            expect(editShortcut(press('Digit5', '5', mods))).not.toBe('select-picture');
        }
    });

    it('Alt+Enter follows a link, no other Enter does (#891)', () => {
        expect(editShortcut(press('Enter', 'Enter', { altKey: true }))).toBe('follow-link');
        expect(editShortcut(press('NumpadEnter', 'Enter', { altKey: true }))).toBe('follow-link');
        for (const mods of [
            {},
            { shiftKey: true },
            { altKey: true, shiftKey: true },
            { altKey: true, ctrlKey: true },
            { altKey: true, metaKey: true },
        ]) {
            expect(editShortcut(press('Enter', 'Enter', mods))).not.toBe('follow-link');
        }
    });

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
               shortcut, but what Ctrl+Alt+letter is, if it is one. */
            expect(
                editShortcut(press(code, key, { ctrlKey: true, altKey: true, shiftKey })),
            ).toEqual(shiftKey ? undefined : WITH_ALT[code]);
        });
    }

    /* Issue #971 - a Latin layout that moves letters: the letter decides. */
    it('follows the letter of a German, a French and a Dvorak keyboard', () => {
        const ctrl = (code: string, key: string, shiftKey = false) =>
            editShortcut(press(code, key, { ctrlKey: true, shiftKey }));
        expect(ctrl('KeyY', 'z')).toBe('undo');
        expect(ctrl('KeyY', 'Z', true)).toBe('redo');
        expect(ctrl('KeyZ', 'y')).toBe('redo');
        expect(ctrl('KeyQ', 'a')).toBe('select-all');
        expect(ctrl('KeyW', 'z')).toBe('undo');
        expect(ctrl('KeyA', 'q')).toEqual({ type: 'CLEAR_FORMATTING', scope: 'Paragraph' });
        /* Copy, cut and paste stay the browser's. */
        expect(ctrl('KeyI', 'c')).toBeUndefined();
        expect(ctrl('KeyB', 'x')).toBeUndefined();
        expect(ctrl('Period', 'v')).toBeUndefined();
        expect(ctrl('Period', 'V', true)).toBe('paste-plain');
    });

    it('matches the physical key where an Arabic layout has another letter', () => {
        expect(editShortcut(press('KeyZ', 'ئ', { ctrlKey: true }))).toBe('undo');
        expect(editShortcut(press('KeyB', 'لا', { ctrlKey: true }))).toEqual({
            type: 'TOGGLE_FORMATTING',
            attr: 'Bold',
        });
    });

    it('leaves the native clipboard keys and other chords alone', () => {
        for (const letter of ['C', 'X', 'V', 'S', 'F', 'H', 'P']) {
            expect(
                editShortcut(press(`Key${letter}`, letter.toLowerCase(), { ctrlKey: true })),
                letter,
            ).toBeUndefined();
        }
        for (const letter of ['B', 'I', 'U', 'E']) {
            expect(
                editShortcut(press(`Key${letter}`, letter, { ctrlKey: true, shiftKey: true })),
                letter,
            ).toBeUndefined();
        }
    });

    it("keeps the Mac's Option+Shift+Cmd+V (Paste and Match Style)", () => {
        expect(
            editShortcut(press('KeyV', '◊', { metaKey: true, altKey: true, shiftKey: true })),
        ).toBe('paste-plain');
    });
});
