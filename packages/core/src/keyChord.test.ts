/* Issue #678 - a shortcut chord, or AltGr typing a character. */
import { describe, expect, it } from 'vitest';
import {
    shortcutChord,
    shortcutCode,
    typesAltGrCharacter,
    type ChordKeyEvent,
} from './keyChord';

/** A keydown; `mods` holds any of `c`trl, `m`eta, `a`lt and `g` = the
 *  browser reports the `AltGraph` modifier state. */
const press = (code: string, key: string, mods = ''): ChordKeyEvent => ({
    code,
    key,
    ctrlKey: mods.includes('c'),
    metaKey: mods.includes('m'),
    altKey: mods.includes('a'),
    getModifierState: (k) => k === 'AltGraph' && mods.includes('g'),
});

/** AltGr characters: layout, physical key, what it types. */
const ALTGR: ReadonlyArray<readonly [string, string, string]> = [
    ['Polish', 'KeyZ', 'ż'],
    ['Polish', 'KeyA', 'ą'],
    ['Polish', 'KeyU', '€'],
    ['Czech', 'KeyB', '{'],
    ['Czech', 'KeyV', '@'],
    ['Hungarian', 'KeyI', 'Í'],
    ['Hungarian', 'KeyY', '>'],
    ['German', 'KeyQ', '@'],
    ['German', 'Digit2', '²'],
    ['German', 'Digit3', '³'],
    ['French', 'Digit3', '#'],
    ['Spanish', 'Digit1', '|'],
    ['Spanish (dead key)', 'Digit4', 'Dead'],
];

describe('AltGr characters are never a shortcut', () => {
    for (const [layout, code, key] of ALTGR) {
        it(`${layout}: ${key} on ${code}`, () => {
            /* Every way a browser reports the same press: AltGr alone, with
               the Ctrl+Alt Windows sent for it, or only that Ctrl+Alt. */
            for (const mods of ['g', 'cag', 'ca', 'cg']) {
                const e = press(code, key, mods);
                if (mods !== 'cg') expect(typesAltGrCharacter(e), mods).toBe(true);
                expect(shortcutChord(e), mods).toBe('none');
            }
        });
    }

    it('an uppercase AltGr character (Shift or Caps Lock) is typed too', () => {
        expect(shortcutChord(press('KeyZ', 'Ż', 'ca'))).toBe('none');
        expect(shortcutChord(press('KeyA', 'Ą', 'cag'))).toBe('none');
    });
});

describe('shortcut chords', () => {
    it('Ctrl or Cmd alone', () => {
        expect(shortcutChord(press('KeyZ', 'z', 'c'))).toBe('ctrl');
        expect(shortcutChord(press('KeyZ', 'z', 'm'))).toBe('ctrl');
        /* An Arabic layout: another letter at the Z position. */
        expect(shortcutChord(press('KeyZ', 'ئ', 'c'))).toBe('ctrl');
        expect(shortcutChord(press('ArrowLeft', 'ArrowLeft', 'c'))).toBe('ctrl');
    });

    it('Ctrl+Alt+digit stays a shortcut of its own (#748)', () => {
        for (const n of ['1', '2', '3']) {
            expect(shortcutChord(press(`Digit${n}`, n, 'ca'))).toBe('ctrl-alt');
        }
        /* French AZERTY: the digit row types `& é "` without Shift. */
        expect(shortcutChord(press('Digit1', '&', 'ca'))).toBe('ctrl-alt');
        expect(shortcutChord(press('Digit2', 'é', 'ca'))).toBe('ctrl-alt');
        expect(shortcutChord(press('Digit3', '"', 'ca'))).toBe('ctrl-alt');
    });

    it('Ctrl+Alt+letter that types no AltGr character is not Ctrl+letter', () => {
        expect(shortcutChord(press('KeyZ', 'z', 'ca'))).toBe('ctrl-alt');
        expect(shortcutChord(press('KeyB', 'B', 'ca'))).toBe('ctrl-alt');
    });

    it('Ctrl+Alt+C on Dvorak: the letter is the key\'s own, wherever it is', () => {
        expect(shortcutChord(press('KeyI', 'c', 'ca'))).toBe('ctrl-alt');
        expect(shortcutChord(press('KeyI', 'c', 'cag'))).toBe('none');
    });

    it('Ctrl+Alt+M on an Arabic keyboard: its letters are the keys\' own (#1280)', () => {
        expect(shortcutChord(press('KeyM', 'ة', 'ca'))).toBe('ctrl-alt');
        expect(shortcutChord(press('KeyC', 'ؤ', 'ca'))).toBe('ctrl-alt');
        expect(shortcutChord(press('KeyM', 'ة', 'cag'))).toBe('none');
        /* Ukrainian has a letter of its own script behind AltGr. */
        expect(shortcutChord(press('KeyU', 'ґ', 'ca'))).toBe('none');
    });

    it('Cmd+Option on a Mac types nothing, whatever `key` reads', () => {
        expect(shortcutChord(press('Digit1', '¡', 'ma'))).toBe('ctrl-alt');
        /* Firefox reports Option as AltGraph there. */
        expect(shortcutChord(press('Digit1', '¡', 'mag'))).toBe('ctrl-alt');
        expect(typesAltGrCharacter(press('KeyB', '∫', 'mag'))).toBe(false);
    });

    it('no Ctrl or Cmd: no chord', () => {
        expect(shortcutChord(press('KeyA', 'a'))).toBe('none');
        expect(shortcutChord(press('KeyA', 'a', 'a'))).toBe('none');
    });

    it('an event without `getModifierState` still decides', () => {
        const { getModifierState: _, ...bare } = press('KeyZ', 'ż', 'ca');
        expect(shortcutChord(bare)).toBe('none');
        const { getModifierState: __, ...ctrl } = press('KeyZ', 'z', 'c');
        expect(shortcutChord(ctrl)).toBe('ctrl');
    });
});

/* Issue #971 - the letter on the key decides, not where the key is. */
describe('shortcutCode', () => {
    it('is the Latin letter, wherever the layout has it', () => {
        for (const [layout, code, key, is] of [
            ['German', 'KeyY', 'z', 'KeyZ'],
            ['German', 'KeyZ', 'y', 'KeyY'],
            ['French', 'KeyQ', 'a', 'KeyA'],
            ['French', 'KeyW', 'z', 'KeyZ'],
            ['French', 'Semicolon', 'm', 'KeyM'],
            ['Dvorak', 'KeyI', 'c', 'KeyC'],
            ['Dvorak', 'Period', 'v', 'KeyV'],
            ['US, Caps Lock', 'KeyB', 'B', 'KeyB'],
            ['no code (a remote desktop)', '', 's', 'KeyS'],
        ] as const) {
            expect(shortcutCode({ key, code }), layout).toBe(is);
        }
    });

    it('is the physical key where the press types no Latin letter', () => {
        expect(shortcutCode({ key: 'ئ', code: 'KeyZ' })).toBe('KeyZ');
        expect(shortcutCode({ key: 'لا', code: 'KeyB' })).toBe('KeyB');
        /* What an Arabic layout types there with Shift. */
        expect(shortcutCode({ key: '/', code: 'KeyL' })).toBe('KeyL');
        expect(shortcutCode({ key: '1', code: 'Digit1' })).toBe('Digit1');
        expect(shortcutCode({ key: 'F3', code: 'F3', keyCode: 114 })).toBe('F3');
        expect(shortcutCode({ key: '5', code: 'Numpad5', keyCode: 101 })).toBe('Numpad5');
        expect(shortcutCode({ key: 'Process', code: 'KeyA', keyCode: 229 })).toBe('KeyA');
        expect(shortcutCode({ key: 'x', code: undefined })).toBe('KeyX');
        expect(shortcutCode({ key: 'Unidentified' })).toBe('');
    });

    it('is the letter an Arabic AZERTY keyboard names the key by', () => {
        expect(shortcutCode({ key: 'ض', code: 'KeyQ', keyCode: 65 })).toBe('KeyA');
        expect(shortcutCode({ key: 'ض', code: 'KeyQ', keyCode: 81 })).toBe('KeyQ');
    });
});
