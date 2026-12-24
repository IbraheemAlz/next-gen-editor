/**
 * The File menu's shortcuts: Ctrl+S (save) and Ctrl+P (print, issue #849).
 *
 * The browser has a command of its own on both keys (save / print the web
 * PAGE), and it follows the letter the keyboard layout gives the key: Ctrl+P
 * sits on another physical key on Dvorak, and on an Arabic layout the same
 * press reports `key: 'ح'`. `shortcutCode` answers both; matching only one
 * of the two would leave some users with the browser's own dialog.
 */
import { shortcutChord, shortcutCode, type ChordKeyEvent } from '@nge/core';

export type FileShortcut = 'save' | 'print';

/** Which File shortcut this press is, if any. */
export function fileShortcut(
    e: ChordKeyEvent & { readonly shiftKey: boolean },
): FileShortcut | undefined {
    if (e.shiftKey || shortcutChord(e) !== 'ctrl') return undefined;
    const code = shortcutCode(e);
    if (code === 'KeyS') return 'save';
    if (code === 'KeyP') return 'print';
    return undefined;
}
