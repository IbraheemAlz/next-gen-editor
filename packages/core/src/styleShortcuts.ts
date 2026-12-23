/**
 * Issue #748 — the paragraph-style shortcuts: Ctrl+Alt+1 / 2 / 3 (Cmd+Option
 * on a Mac) apply Heading 1 / 2 / 3, as in Word for the web and Google Docs.
 * ONE table: the host's key handler asks `headingShortcut`, a style menu
 * labels its rows with `styleShortcutLabel`.
 *
 * Matched on `KeyboardEvent.code` (the physical top-row digit — an Arabic
 * or AZERTY layout reports another `key` there). AltGr is never a shortcut:
 * Windows reports it as Ctrl+Alt, and AltGr+2 / AltGr+3 type `²` / `³` on a
 * German layout; `shortcutChord` (issue #678), the rule every shortcut
 * shares, leaves those presses to typing. Shift turns it off too (Ctrl+Alt+Shift+digit is no Word binding).
 *
 * Pure (no DOM access beyond the event's own fields) so it is unit-tested.
 */

import { shortcutChord, type ChordKeyEvent } from './keyChord';

/** The subset of `KeyboardEvent` the decision reads. */
export interface StyleKeyEvent extends ChordKeyEvent {
    readonly code: string;
    readonly shiftKey: boolean;
}

const HEADINGS: Readonly<Record<string, string>> = {
    Digit1: 'Heading1',
    Digit2: 'Heading2',
    Digit3: 'Heading3',
};

/** The paragraph style id the key applies, or `undefined`. */
export function headingShortcut(e: StyleKeyEvent): string | undefined {
    if (e.shiftKey || shortcutChord(e) !== 'ctrl-alt') return undefined;
    return HEADINGS[e.code];
}

/** The shortcut label a style menu row shows (`Ctrl+Alt+1`, `⌘⌥1` on a
 *  Mac), if the style has one. */
export function styleShortcutLabel(styleId: string, mac: boolean): string | undefined {
    const code = Object.keys(HEADINGS).find((k) => HEADINGS[k] === styleId);
    if (!code) return undefined;
    return `${mac ? '⌘⌥' : 'Ctrl+Alt+'}${code.slice('Digit'.length)}`;
}
