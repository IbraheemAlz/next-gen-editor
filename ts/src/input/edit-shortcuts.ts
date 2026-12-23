/* The document's Ctrl / Cmd shortcuts, as ONE pure table (issue #678).
 *
 * Matched on `KeyboardEvent.code`, the physical key: `key` is layout
 * dependent, an Arabic layout reports a non-Latin letter at the Z position.
 * That is also why every layout with a character on AltGr + one of these
 * keys was hit when the match only asked for `ctrlKey`: Windows sends AltGr
 * as Ctrl+Alt, so Polish AltGr+Z undid instead of typing `ż`. The chord is
 * therefore decided by `@nge/core` `shortcutChord`, the one rule every
 * shortcut handler shares. */
import { shortcutChord, type ChordKeyEvent } from '@nge/core';
import type { FormattingToggle } from '../engine/types';

export interface EditKeyEvent extends ChordKeyEvent {
    readonly shiftKey: boolean;
}

/** What a shortcut does; a `FormattingToggle` toggles that attribute. */
export type EditShortcut =
    | 'select-all'
    | 'undo'
    | 'redo'
    | 'paste-plain'
    | 'link'
    | FormattingToggle;

/** The shortcut this keydown is, or `undefined` (type it / leave it to the
 *  browser). */
export function editShortcut(e: EditKeyEvent): EditShortcut | undefined {
    const chord = shortcutChord(e);
    /* Ctrl/Cmd+Shift+V, and the Mac's own Option+Shift+Cmd+V (Paste and
       Match Style). */
    if (e.code === 'KeyV' && e.shiftKey && (chord === 'ctrl' || e.metaKey)) return 'paste-plain';
    if (chord !== 'ctrl') return undefined;
    if (e.code === 'KeyY') return 'redo';
    if (e.shiftKey) return e.code === 'KeyZ' ? 'redo' : undefined;
    switch (e.code) {
        case 'KeyA':
            return 'select-all';
        case 'KeyZ':
            return 'undo';
        case 'KeyK':
            return 'link';
        case 'KeyB':
            return 'Bold';
        case 'KeyI':
            return 'Italic';
        case 'KeyU':
            return 'Underline';
        default:
            return undefined;
    }
}
