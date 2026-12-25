/* Issue #848 - the formatting shortcuts: every row, AltGr, layouts, a Mac. */
import { describe, expect, it } from 'vitest';
import {
    FORMAT_SHORTCUT_IDS,
    formatShortcut,
    formatShortcutLabel,
    withShortcut,
    type FormatKeyEvent,
    type FormatShortcutId,
} from './formatShortcuts';

const press = (
    code: string,
    mods: string,
    key = code.replace(/^(Key|Digit)/, '').toLowerCase(),
): FormatKeyEvent => ({
    code,
    key,
    ctrlKey: mods.includes('C'),
    shiftKey: mods.includes('S'),
    altKey: mods.includes('A'),
    metaKey: mods.includes('M'),
    getModifierState: (k) => k === 'AltGraph' && mods.includes('G'),
});

const op = (what: string) => ({ type: 'FORMAT_SELECTION', op: what });
const toggle = (attr: string) => ({ type: 'TOGGLE_FORMATTING', attr });
const insert = (text: string) => ({ type: 'INSERT_TEXT', at: undefined, text });

/* id, the first chord, its label, what it does. */
const TABLE: readonly (readonly [FormatShortcutId, string, string, string, unknown])[] = [
    ['bold', 'KeyB', 'C', 'Ctrl+B', toggle('Bold')],
    ['italic', 'KeyI', 'C', 'Ctrl+I', toggle('Italic')],
    ['underline', 'KeyU', 'C', 'Ctrl+U', toggle('Underline')],
    ['strike', 'KeyX', 'CS', 'Ctrl+Shift+X', toggle('Strike')],
    ['subscript', 'Equal', 'C', 'Ctrl+=', toggle('Subscript')],
    ['superscript', 'Equal', 'CS', 'Ctrl+Shift+=', toggle('Superscript')],
    ['caps', 'KeyA', 'CS', 'Ctrl+Shift+A', toggle('Caps')],
    ['small-caps', 'KeyK', 'CS', 'Ctrl+Shift+K', toggle('SmallCaps')],
    ['font-larger', 'Period', 'CS', 'Ctrl+Shift+>', op('FontLarger')],
    ['font-smaller', 'Comma', 'CS', 'Ctrl+Shift+<', op('FontSmaller')],
    ['font-point-up', 'BracketRight', 'C', 'Ctrl+]', op('FontPointUp')],
    ['font-point-down', 'BracketLeft', 'C', 'Ctrl+[', op('FontPointDown')],
    ['font-dialog', 'KeyD', 'C', 'Ctrl+D', 'font-dialog'],
    ['change-case', 'F3', 'S', 'Shift+F3', { type: 'CHANGE_CASE', to: 'Cycle' }],
    ['align-left', 'KeyL', 'C', 'Ctrl+L', op('AlignLeft')],
    ['align-center', 'KeyE', 'C', 'Ctrl+E', op('AlignCenter')],
    ['align-right', 'KeyR', 'C', 'Ctrl+R', op('AlignRight')],
    ['align-justify', 'KeyJ', 'C', 'Ctrl+J', op('AlignJustify')],
    ['indent-more', 'KeyM', 'C', 'Ctrl+M', op('IndentMore')],
    ['indent-less', 'KeyM', 'CS', 'Ctrl+Shift+M', op('IndentLess')],
    ['spacing-single', 'Digit1', 'C', 'Ctrl+1', op('SpacingSingle')],
    ['spacing-double', 'Digit2', 'C', 'Ctrl+2', op('SpacingDouble')],
    ['spacing-one-and-half', 'Digit5', 'C', 'Ctrl+5', op('SpacingOneAndHalf')],
    ['bullet-list', 'Period', 'C', 'Ctrl+.', op('BulletList')],
    ['numbered-list', 'Slash', 'C', 'Ctrl+/', op('NumberedList')],
    [
        'normal-style',
        'KeyN',
        'CS',
        'Ctrl+Shift+N',
        { type: 'APPLY_STYLE', range: undefined, style_id: 'Normal' },
    ],
    [
        'clear-character',
        'Space',
        'C',
        'Ctrl+Space',
        { type: 'CLEAR_FORMATTING', scope: 'Character' },
    ],
    ['clear-paragraph', 'KeyQ', 'C', 'Ctrl+Q', { type: 'CLEAR_FORMATTING', scope: 'Paragraph' }],
    ['copy-formatting', 'KeyC', 'CA', 'Ctrl+Alt+C', { type: 'COPY_FORMATTING' }],
    ['paste-formatting', 'KeyV', 'CA', 'Ctrl+Alt+V', { type: 'PASTE_FORMATTING' }],
    ['new-comment', 'KeyM', 'CA', 'Ctrl+Alt+M', 'new-comment'],
    ['footnote', 'KeyF', 'CA', 'Ctrl+Alt+F', { type: 'INSERT_FOOTNOTE' }],
    ['endnote', 'KeyD', 'CA', 'Ctrl+Alt+D', { type: 'INSERT_ENDNOTE' }],
    ['no-break-space', 'Space', 'CS', 'Ctrl+Shift+Space', insert('\u00a0')],
    ['no-break-hyphen', 'Minus', 'CS', 'Ctrl+Shift+-', insert('\u2011')],
    ['optional-hyphen', 'Minus', 'CA', 'Ctrl+Alt+-', insert('\u00ad')],
    ['page-break', 'Enter', 'C', 'Ctrl+Enter', { type: 'INSERT_PAGE_BREAK' }],
    ['column-break', 'Enter', 'CS', 'Ctrl+Shift+Enter', { type: 'INSERT_COLUMN_BREAK' }],
    ['equation', 'Equal', 'A', 'Alt+=', { type: 'INSERT_EQUATION' }],
    ['move-up', 'ArrowUp', 'AS', 'Alt+Shift+↑', { type: 'MOVE_PARAGRAPHS', up: true }],
    ['move-down', 'ArrowDown', 'AS', 'Alt+Shift+↓', { type: 'MOVE_PARAGRAPHS', up: false }],
    ['formatting-marks', 'KeyP', 'CS', 'Ctrl+Shift+P', 'formatting-marks'],
];

describe('formatShortcut', () => {
    for (const [id, code, mods, label, run] of TABLE) {
        it(`${label}: ${id}`, () => {
            expect(formatShortcut(press(code, mods), false)).toEqual(run);
            expect(formatShortcutLabel(id, false)).toBe(label);
            /* Without its modifiers, or with AltGr, the key types. */
            expect(formatShortcut(press(code, ''), false)).toBeUndefined();
            expect(formatShortcut(press(code, `${mods}G`, '¤'), false)).toBeUndefined();
        });
    }

    it('has a test row for every shortcut', () => {
        expect(TABLE.map(([id]) => id).sort()).toEqual([...FORMAT_SHORTCUT_IDS].sort());
    });

    it('has the second keys', () => {
        expect(formatShortcut(press('KeyL', 'CS'), false)).toEqual(op('BulletList'));
        expect(formatShortcut(press('Minus', 'AS', '_'), false)).toEqual(insert('\u2011'));
        expect(formatShortcut(press('NumpadEnter', 'C', 'Enter'), false)).toEqual({
            type: 'INSERT_PAGE_BREAK',
        });
    });

    it('matches the physical key on an Arabic layout', () => {
        expect(formatShortcut(press('KeyL', 'C', 'م'), false)).toEqual(op('AlignLeft'));
        expect(formatShortcut(press('Period', 'C', 'ز'), false)).toEqual(op('BulletList'));
        /* With Shift it types punctuation on letter keys. */
        expect(formatShortcut(press('KeyL', 'CS', '/'), false)).toEqual(op('BulletList'));
        expect(formatShortcut(press('KeyM', 'CS', "'"), false)).toEqual(op('IndentLess'));
    });

    /* Issue #971 - Ctrl+A on a French keyboard was Ctrl+Q here, and Ctrl+C
       on a Dvorak one Ctrl+I. */
    it('matches the letter where a Latin layout moves it', () => {
        expect(formatShortcut(press('KeyQ', 'C', 'a'), false)).toBeUndefined();
        expect(formatShortcut(press('KeyA', 'C', 'q'), false)).toEqual({
            type: 'CLEAR_FORMATTING',
            scope: 'Paragraph',
        });
        expect(formatShortcut(press('Semicolon', 'C', 'm'), false)).toEqual(op('IndentMore'));
        expect(formatShortcut(press('KeyI', 'C', 'c'), false)).toBeUndefined();
        expect(formatShortcut(press('KeyG', 'C', 'i'), false)).toEqual(toggle('Italic'));
        expect(formatShortcut(press('KeyI', 'CA', 'c'), false)).toEqual({
            type: 'COPY_FORMATTING',
        });
    });

    it('takes Alt+= where the layout types it', () => {
        const equation = { type: 'INSERT_EQUATION' };
        expect(formatShortcut(press('Equal', 'A', '='), false)).toEqual(equation);
        expect(formatShortcut(press('Digit0', 'AS', '='), false)).toEqual(equation);
        expect(formatShortcut(press('Equal', 'AS', '+'), false)).toBeUndefined();
        expect(formatShortcut(press('Equal', 'CA', '='), false)).toBeUndefined();
        /* Option types a character on a Mac: this one is the not-equal sign. */
        expect(formatShortcut(press('Equal', 'A', '\u2260'), true)).toBeUndefined();
        expect(formatShortcutLabel('equation', true)).toBeUndefined();
    });

    it('leaves the browser its zoom, on every layout', () => {
        expect(formatShortcut(press('Minus', 'C', '-'), false)).toBeUndefined();
        expect(formatShortcut(press('Digit0', 'C', '0'), false)).toBeUndefined();
        expect(formatShortcut(press('NumpadAdd', 'C', '+'), false)).toBeUndefined();
        /* German: `+` is where US has `]`, `-` where US has `/`. */
        expect(formatShortcut(press('BracketRight', 'C', '+'), false)).toBeUndefined();
        expect(formatShortcut(press('Slash', 'C', '-'), false)).toBeUndefined();
    });

    it('leaves the keys other features own', () => {
        for (const code of ['KeyF', 'KeyH', 'KeyK', 'KeyP', 'KeyC', 'KeyX', 'KeyV', 'KeyS']) {
            expect(formatShortcut(press(code, 'C'), false), code).toBeUndefined();
        }
        expect(formatShortcut(press('KeyD', 'CS'), false)).toBeUndefined();
    });

    it('has the key of Google Docs for strikethrough too', () => {
        expect(formatShortcut(press('Digit5', 'AS'), false)).toEqual(toggle('Strike'));
    });

    it('on a Mac: Cmd, no Option characters', () => {
        expect(formatShortcut(press('KeyE', 'M'), true)).toEqual(op('AlignCenter'));
        expect(formatShortcut(press('Digit5', 'AS', 'ﬁ'), true)).toBeUndefined();
        expect(formatShortcut(press('KeyX', 'MS'), true)).toEqual(toggle('Strike'));
        expect(formatShortcutLabel('strike', true)).toBe('⇧⌘X');
        expect(formatShortcutLabel('align-center', true)).toBe('⌘E');
        expect(formatShortcutLabel('copy-formatting', true)).toBe('⌥⌘C');
        expect(formatShortcutLabel('clear-character', true)).toBe('⌃Space');
        expect(formatShortcutLabel('change-case', true)).toBe('⇧F3');
        expect(withShortcut('Bold', 'bold', true)).toBe('Bold (⌘B)');
    });

    /* Issue #1380 - Cmd+Option+D is the key of the Dock. */
    it('has the endnote key of Word for Mac there', () => {
        expect(formatShortcut(press('KeyE', 'MA'), true)).toEqual({ type: 'INSERT_ENDNOTE' });
        expect(formatShortcut(press('KeyD', 'MA'), true)).toBeUndefined();
        expect(formatShortcut(press('KeyE', 'CA'), false)).toBeUndefined();
        expect(formatShortcutLabel('endnote', true)).toBe('⌥⌘E');
        expect(formatShortcutLabel('footnote', true)).toBe('⌥⌘F');
    });
});
