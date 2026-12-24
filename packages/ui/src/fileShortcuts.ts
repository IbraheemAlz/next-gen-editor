/**
 * The File menu's shortcuts: Ctrl+S (save) and Ctrl+P (print, issue #849).
 *
 * The browser has a command of its own on both keys (save / print the web
 * PAGE), and it follows the letter the keyboard layout gives the key: Ctrl+P
 * sits on another physical key on Dvorak, and on an Arabic layout the same
 * press reports `key: 'ح'`. So the letter decides when the press types a
 * Latin one, else the physical key does - matching only one of the two would
 * leave some users with the browser's own dialog.
 */
import { shortcutChord, type ChordKeyEvent } from '@nge/core';

export type FileShortcut = 'save' | 'print';

/** Which File shortcut this press is, if any. */
export function fileShortcut(
    e: ChordKeyEvent & { readonly shiftKey: boolean },
): FileShortcut | undefined {
    if (e.shiftKey || shortcutChord(e) !== 'ctrl') return undefined;
    const typed = e.key.toLowerCase();
    const letter = /^[a-z]$/.test(typed)
        ? typed
        : /^Key([A-Z])$/.exec(e.code ?? '')?.[1]?.toLowerCase();
    if (letter === 's') return 'save';
    if (letter === 'p') return 'print';
    return undefined;
}
