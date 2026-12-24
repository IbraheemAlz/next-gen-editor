/**
 * The File menu's shortcuts: Ctrl+S (save), Ctrl+Shift+S and F12 (save as,
 * issue #895: both are Word's) and Ctrl+P (print, issue #849).
 *
 * The browser has a command of its own on both keys (save / print the web
 * PAGE), and it follows the letter the keyboard layout gives the key: Ctrl+P
 * sits on another physical key on Dvorak, and on an Arabic layout the same
 * press reports `key: 'ح'`. `shortcutCode` answers both; matching only one
 * of the two would leave some users with the browser's own dialog.
 */
import { shortcutChord, shortcutCode, type ChordKeyEvent } from '@nge/core';

export type FileShortcut = 'save' | 'save-as' | 'print';

/** Which File shortcut this press is, if any. */
export function fileShortcut(
    e: ChordKeyEvent & { readonly shiftKey: boolean },
): FileShortcut | undefined {
    if (e.key === 'F12') {
        return e.shiftKey || e.ctrlKey || e.metaKey || e.altKey ? undefined : 'save-as';
    }
    if (shortcutChord(e) !== 'ctrl') return undefined;
    const code = shortcutCode(e);
    if (code === 'KeyS') return e.shiftKey ? 'save-as' : 'save';
    if (code === 'KeyP' && !e.shiftKey) return 'print';
    return undefined;
}
