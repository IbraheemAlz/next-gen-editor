/**
 * Issue #678 — ONE rule for "is this key press a shortcut, or is it AltGr
 * typing a character?".
 *
 * AltGr is the third shift level of most European layouts: Polish AltGr+Z is
 * `ż`, AltGr+A is `ą`; Czech AltGr+B is `{`, AltGr+V is `@`. Windows has no
 * AltGr key of its own - it delivers Ctrl+Alt - so a handler that only asks
 * for `ctrlKey` takes the character for a Ctrl shortcut (undo, select all,
 * bold, ...) and swallows it. Every shortcut handler therefore asks
 * {@link shortcutChord} instead of reading `ctrlKey` / `metaKey` itself:
 *
 * - `'ctrl'`: Ctrl (Cmd on a Mac) without Alt - Ctrl+Z, Ctrl+B, ...;
 * - `'ctrl-alt'`: Ctrl+Alt (Cmd+Option) held as a real shortcut chord -
 *   Word's Ctrl+Alt+1 / 2 / 3. Never the same command as `'ctrl'`;
 * - `'none'`: no shortcut chord - plain keys, Alt alone, and every press
 *   AltGr turned into a character ({@link typesAltGrCharacter}).
 *
 * Issue #971 — and ONE rule for "which key is it?": {@link shortcutCode}.
 *
 * Pure (reads the event's own fields only), so it is unit-tested.
 */

/** The subset of `KeyboardEvent` the rule reads. */
export interface ChordKeyEvent {
    /** What the press types (`KeyboardEvent.key`). */
    readonly key: string;
    /** The physical key (`KeyboardEvent.code`). */
    readonly code?: string | undefined;
    /** `KeyboardEvent.keyCode`: 65 - 90 name the Latin letter the keyboard
     *  layout gives the key, also where it types another script. */
    readonly keyCode?: number | undefined;
    readonly ctrlKey: boolean;
    readonly metaKey: boolean;
    readonly altKey: boolean;
    getModifierState?(key: string): boolean;
}

export type ShortcutChord = 'none' | 'ctrl' | 'ctrl-alt';

/** What the digit row 0 - 9 types unshifted on a French AZERTY keyboard
 *  (its digits need Shift): there `&` on `Digit1` is the key's own
 *  character, not an AltGr one. */
const AZERTY_DIGIT_ROW = 'à&é"\'(-è_ç';

const LATIN_LETTER = /^[a-z]$/i;

const ARABIC_LETTER = /^\p{Script=Arabic}$/u;

/** Whether `key` is what the physical key `code` types without AltGr. A
 *  Latin letter always is, wherever the layout has it (AltGr adds other
 *  characters), and so is an Arabic one (issue #1280): the Arabic layouts have
 *  their letters on the keys themselves. Keys other than letters and digits
 *  carry no name to compare with, so their character counts as their own. */
function isOwnCharacter(code: string | undefined, key: string): boolean {
    if (LATIN_LETTER.test(key) || ARABIC_LETTER.test(key)) return true;
    if (/^Key[A-Z]$/.test(code ?? '')) return false;
    const digit = /^Digit(\d)$/.exec(code ?? '')?.[1];
    if (digit !== undefined) return key === digit || key === AZERTY_DIGIT_ROW[Number(digit)];
    return true;
}

/** Whether AltGr made this press a character, so it must be typed. The
 *  browser says so through the `AltGraph` modifier state; where it only
 *  reports the Ctrl+Alt Windows sent, the press gives itself away by typing
 *  a character (or starting a dead key) that is not the key's own. A press
 *  with Cmd held types nothing: Firefox on a Mac sets `AltGraph` for the
 *  Option key, and Cmd+Option+1 is a shortcut there. */
export function typesAltGrCharacter(e: ChordKeyEvent): boolean {
    if (e.metaKey) return false;
    if (e.getModifierState?.('AltGraph')) return true;
    if (!e.ctrlKey || !e.altKey) return false;
    if (e.key === 'Dead') return true;
    return Array.from(e.key).length === 1 && !isOwnCharacter(e.code, e.key);
}

/** The key a shortcut table looks up, spelled as a `KeyboardEvent.code`
 *  (issue #971): the Latin letter the press types, wherever the layout has
 *  it. Ctrl+Z is the physical key `KeyY` on a German keyboard, Ctrl+A is
 *  `KeyQ` on a French one and Ctrl+C `KeyI` on Dvorak. A press that types no
 *  Latin letter is the letter its layout names the key by (an Arabic AZERTY
 *  keyboard), else the physical key. Never compare `code` with a letter key
 *  yourself. */
export function shortcutCode(e: Pick<ChordKeyEvent, 'key' | 'code' | 'keyCode'>): string {
    if (LATIN_LETTER.test(e.key)) return `Key${e.key.toUpperCase()}`;
    /* Capitals only: 97 - 122 are the number pad and the function keys. */
    const letter = String.fromCharCode(e.keyCode ?? 0);
    return /[A-Z]/.test(letter) ? `Key${letter}` : (e.code ?? '');
}

/** The shortcut chord this press holds (see the module docs). */
export function shortcutChord(e: ChordKeyEvent): ShortcutChord {
    if (!(e.ctrlKey || e.metaKey) || typesAltGrCharacter(e)) return 'none';
    return e.altKey ? 'ctrl-alt' : 'ctrl';
}

/** Ctrl+Z, and Ctrl+Y or Ctrl+Shift+Z: the keys of the document's history,
 *  also where the focus is beside the document. */
export function historyShortcut(
    e: ChordKeyEvent & { readonly shiftKey: boolean },
): 'undo' | 'redo' | undefined {
    if (shortcutChord(e) !== 'ctrl') return undefined;
    const code = shortcutCode(e);
    if (code === 'KeyZ') return e.shiftKey ? 'redo' : 'undo';
    return code === 'KeyY' && !e.shiftKey ? 'redo' : undefined;
}
