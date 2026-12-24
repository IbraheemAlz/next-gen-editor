import { describe, expect, it } from 'vitest';
import { headingShortcut, styleShortcutLabel, type StyleKeyEvent } from './styleShortcuts';

const key = (code: string, mods: Partial<StyleKeyEvent> & { altGr?: boolean } = {}): StyleKeyEvent => ({
    code,
    key: mods.key ?? code.replace(/^(Digit|Key)/, '').toLowerCase(),
    ctrlKey: mods.ctrlKey ?? true,
    metaKey: mods.metaKey ?? false,
    altKey: mods.altKey ?? true,
    shiftKey: mods.shiftKey ?? false,
    getModifierState: (k: string) => k === 'AltGraph' && mods.altGr === true,
});

describe('headingShortcut (issue #748)', () => {
    it('maps Ctrl+Alt+1 / 2 / 3 to Heading 1 / 2 / 3', () => {
        expect(headingShortcut(key('Digit1'))).toBe('Heading1');
        expect(headingShortcut(key('Digit2'))).toBe('Heading2');
        expect(headingShortcut(key('Digit3'))).toBe('Heading3');
    });
    it('maps Ctrl+Alt+0 to Normal (issue #848)', () => {
        expect(headingShortcut(key('Digit0'))).toBe('Normal');
        expect(headingShortcut(key('Digit0', { shiftKey: true }))).toBeUndefined();
        expect(styleShortcutLabel('Normal', false)).toBe('Ctrl+Alt+0');
    });
    it('accepts Cmd+Option on a Mac', () => {
        expect(headingShortcut(key('Digit2', { ctrlKey: false, metaKey: true }))).toBe('Heading2');
    });
    it('ignores other digits, missing modifiers, Shift and AltGr', () => {
        expect(headingShortcut(key('Digit4'))).toBeUndefined();
        expect(headingShortcut(key('Digit1', { altKey: false }))).toBeUndefined();
        expect(headingShortcut(key('Digit1', { ctrlKey: false }))).toBeUndefined();
        expect(headingShortcut(key('Digit1', { shiftKey: true }))).toBeUndefined();
        expect(headingShortcut(key('Digit2', { altGr: true }))).toBeUndefined();
        expect(headingShortcut(key('KeyB'))).toBeUndefined();
        /* Issue #678 - AltGr reported as Ctrl+Alt only: the character tells. */
        expect(headingShortcut(key('Digit2', { key: '²' }))).toBeUndefined();
        /* French AZERTY types `&` there without AltGr: still the shortcut. */
        expect(headingShortcut(key('Digit1', { key: '&' }))).toBe('Heading1');
    });
    it('labels the style menu rows', () => {
        expect(styleShortcutLabel('Heading1', false)).toBe('Ctrl+Alt+1');
        expect(styleShortcutLabel('Heading3', true)).toBe('⌘⌥3');
        expect(styleShortcutLabel('Quote', false)).toBeUndefined();
    });
});
