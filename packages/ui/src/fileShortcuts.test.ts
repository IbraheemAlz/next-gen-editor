import { describe, expect, it } from 'vitest';
import { fileShortcut } from './fileShortcuts';

/* Issue #849 - Ctrl+P must reach the print flow on every keyboard, or the
 * browser prints the web page. */

const press = (key: string, code: string, over: Record<string, unknown> = {}) => ({
    key,
    code,
    ctrlKey: true,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    ...over,
});

describe('fileShortcut', () => {
    it('knows Ctrl+S and Ctrl+P, and Cmd on a Mac', () => {
        expect(fileShortcut(press('p', 'KeyP'))).toBe('print');
        expect(fileShortcut(press('s', 'KeyS'))).toBe('save');
        expect(fileShortcut(press('p', 'KeyP', { ctrlKey: false, metaKey: true }))).toBe('print');
        expect(fileShortcut(press('P', 'KeyP'))).toBe('print'); // Caps Lock
    });

    it('works on an Arabic layout, where the key types an Arabic letter', () => {
        expect(fileShortcut(press('ح', 'KeyP'))).toBe('print');
        expect(fileShortcut(press('س', 'KeyS'))).toBe('save');
    });

    it('follows the letter on a layout that moves it (Dvorak)', () => {
        expect(fileShortcut(press('p', 'KeyR'))).toBe('print');
        expect(fileShortcut(press('l', 'KeyP'))).toBeUndefined();
        expect(fileShortcut(press('s', 'Semicolon'))).toBe('save');
    });

    it('knows both keys of Save as, and nothing else on them', () => {
        expect(fileShortcut(press('S', 'KeyS', { shiftKey: true }))).toBe('save-as');
        expect(fileShortcut(press('س', 'KeyS', { shiftKey: true }))).toBe('save-as');
        expect(fileShortcut(press('F12', 'F12', { ctrlKey: false }))).toBe('save-as');
        for (const held of ['ctrlKey', 'shiftKey', 'altKey', 'metaKey']) {
            const other = press('F12', 'F12', { ctrlKey: false, [held]: true });
            expect(fileShortcut(other), held).toBeUndefined();
        }
    });

    it('leaves every other press alone', () => {
        expect(fileShortcut(press('p', 'KeyP', { ctrlKey: false }))).toBeUndefined();
        expect(fileShortcut(press('P', 'KeyP', { shiftKey: true }))).toBeUndefined();
        expect(fileShortcut(press('a', 'KeyA'))).toBeUndefined();
        expect(fileShortcut(press('Enter', 'Enter'))).toBeUndefined();
        /* Polish AltGr+S types ś: Windows sends Ctrl+Alt for AltGr. */
        expect(fileShortcut(press('ś', 'KeyS', { altKey: true }))).toBeUndefined();
        expect(fileShortcut(press('p', 'KeyP', { altKey: true }))).toBeUndefined();
    });
});
