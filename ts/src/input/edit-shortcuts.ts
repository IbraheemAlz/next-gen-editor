/* The document's Ctrl / Cmd shortcuts, as ONE pure table (issues #678 /
 * #848): the editing keys here, the formatting keys in `@nge/core`
 * `formatShortcuts.ts`, which the toolbar's tooltips read too.
 *
 * Two rules of `@nge/core` `keyChord.ts` decide a press, the same for every
 * shortcut handler. `shortcutCode` says WHICH key it is: the Latin letter
 * the layout has there (issue #971: German Ctrl+Z is the physical key
 * `KeyY`), else the physical key (an Arabic layout types no Latin letter).
 * `shortcutChord` says whether it is a chord at all: Windows sends AltGr as
 * Ctrl+Alt, so Polish AltGr+Z would undo instead of typing `ż`. */
import {
    formatShortcut,
    shortcutChord,
    shortcutCode,
    type FormatKeyEvent,
    type FormatShortcutAction,
} from '@nge/core';

export type EditKeyEvent = FormatKeyEvent;

/** What a shortcut does: an editing action, the link dialog, or a
 *  formatting key's command to post / dialog to open. */
export type EditShortcut =
    | 'select-all'
    | 'select-picture'
    | 'undo'
    | 'redo'
    | 'paste-plain'
    | 'link'
    | 'follow-link'
    | 'screen-reader'
    | FormatShortcutAction;

/** The shortcut this keydown is, or `undefined` (type it / leave it to the
 *  browser). */
export function editShortcut(e: EditKeyEvent): EditShortcut | undefined {
    const chord = shortcutChord(e);
    const code = shortcutCode(e);
    /* Ctrl/Cmd+Shift+V, and the Mac's own Option+Shift+Cmd+V (Paste and
       Match Style). */
    if (code === 'KeyV' && e.shiftKey && (chord === 'ctrl' || e.metaKey)) return 'paste-plain';
    if (chord === 'ctrl') {
        if (code === 'KeyY' && !e.shiftKey) return 'redo';
        if (code === 'KeyZ') return e.shiftKey ? 'redo' : 'undo';
        if (code === 'KeyA' && !e.shiftKey) return 'select-all';
        if (code === 'KeyK' && !e.shiftKey) return 'link';
    }
    if (chord === 'ctrl-alt' && !e.shiftKey) {
        /* Issue #1322 — Google Docs' key for screen reader support. */
        if (code === 'KeyZ') return 'screen-reader';
        /* Issue #1453 — Word's key for an object the text flows around. */
        if (code === 'Digit5') return 'select-picture';
    }
    /* Issue #891 — Google Docs' key; Word for the web's is not measured. */
    if (e.key === 'Enter' && e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
        return 'follow-link';
    }
    return formatShortcut(e);
}
