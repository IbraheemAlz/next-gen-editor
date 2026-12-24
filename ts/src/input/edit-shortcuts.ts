/* The document's Ctrl / Cmd shortcuts, as ONE pure table (issues #678 /
 * #848): the editing keys here, the formatting keys in `@nge/core`
 * `formatShortcuts.ts`, which the toolbar's tooltips read too.
 *
 * Matched on `KeyboardEvent.code`, the physical key: `key` is layout
 * dependent, an Arabic layout reports a non-Latin letter at the Z position.
 * That is also why every layout with a character on AltGr + one of these
 * keys was hit when the match only asked for `ctrlKey`: Windows sends AltGr
 * as Ctrl+Alt, so Polish AltGr+Z undid instead of typing `ż`. The chord is
 * therefore decided by `@nge/core` `shortcutChord`, the one rule every
 * shortcut handler shares. */
import {
    formatShortcut,
    shortcutChord,
    type FormatKeyEvent,
    type FormatShortcutAction,
} from '@nge/core';

export type EditKeyEvent = FormatKeyEvent;

/** What a shortcut does: an editing action, the link dialog, or a
 *  formatting key's command to post / dialog to open. */
export type EditShortcut =
    | 'select-all'
    | 'undo'
    | 'redo'
    | 'paste-plain'
    | 'link'
    | FormatShortcutAction;

/** The shortcut this keydown is, or `undefined` (type it / leave it to the
 *  browser). */
export function editShortcut(e: EditKeyEvent): EditShortcut | undefined {
    const chord = shortcutChord(e);
    /* Ctrl/Cmd+Shift+V, and the Mac's own Option+Shift+Cmd+V (Paste and
       Match Style). */
    if (e.code === 'KeyV' && e.shiftKey && (chord === 'ctrl' || e.metaKey)) return 'paste-plain';
    if (chord === 'ctrl') {
        if (e.code === 'KeyY') return 'redo';
        if (e.code === 'KeyZ') return e.shiftKey ? 'redo' : 'undo';
        if (e.code === 'KeyA' && !e.shiftKey) return 'select-all';
        if (e.code === 'KeyK' && !e.shiftKey) return 'link';
    }
    return formatShortcut(e);
}
