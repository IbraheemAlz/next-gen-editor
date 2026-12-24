/**
 * Issue #1267 — Word's keys for the direction of a paragraph: Ctrl and a Shift
 * key, pressed and let go with no other key in between. The Shift key stands on
 * the side the lines begin at: the right one for right-to-left.
 *
 * They are no row of `formatShortcuts.ts`: they count when they come UP, and
 * whatever is pressed in between (Ctrl+Shift+V) takes them for itself. As in
 * Word they are there only for somebody who writes from right to left, or a
 * chord that was given up halfway would turn a paragraph for everybody else.
 */
import { chordLabel, onApple, type KeyChord } from './formatShortcuts';
import { interfaceLanguage, t } from './i18n';
import type { Direction } from './types';

/** The subset of `KeyboardEvent` the rule reads. */
export interface DirectionKeyEvent {
    readonly code?: string | undefined;
    readonly ctrlKey: boolean;
    readonly shiftKey: boolean;
    readonly altKey: boolean;
    readonly metaKey: boolean;
    readonly repeat?: boolean;
}

const SIDES: Readonly<Record<string, Direction>> = { ShiftLeft: 'Ltr', ShiftRight: 'Rtl' };
const side = (e: DirectionKeyEvent): Direction | undefined => SIDES[e.code ?? ''];
const isCtrl = (e: DirectionKeyEvent): boolean => /^Control/.test(e.code ?? '');

/** The two keys as they go down and come up. */
export class DirectionKeys {
    private held: Direction | undefined;
    private taken = false;

    /** Every key that goes down. */
    down(e: DirectionKeyEvent): void {
        if (e.repeat) return;
        const at = side(e);
        const first = at ? !e.ctrlKey : isCtrl(e) && !e.shiftKey;
        if (first) this.taken = false;
        const other = !at && !isCtrl(e);
        /* Both Shift keys are no side. */
        const both = at !== undefined && this.held !== undefined && this.held !== at;
        if (other || both || e.altKey || e.metaKey) this.taken = true;
        if (at) this.held = at;
    }

    /** Every key that comes up: the direction it asks for. */
    up(e: DirectionKeyEvent): Direction | undefined {
        const chord = side(e) ? e.ctrlKey : isCtrl(e) && e.shiftKey;
        const asked = chord && !this.taken ? this.held : undefined;
        if (side(e) || asked) this.held = undefined;
        return asked;
    }

    /** The keys held now mean something else: a press of the mouse, an input
     *  method, a window that got the keys. */
    forget(): void {
        this.held = undefined;
        this.taken = true;
    }
}

const FROM_THE_RIGHT = /^(ar|arc|ckb|dv|fa|he|iw|ks|nqo|ps|sd|syr|ug|ur|yi)(-|$)/i;

const ofTheReader = (): readonly string[] => [
    interfaceLanguage(),
    ...(globalThis.navigator?.languages ?? []),
];

/** Whether one of a reader's languages, the interface's or the browser's, is
 *  written from right to left. */
export const writesFromTheRight = (languages = ofTheReader()): boolean =>
    languages.some((language) => FROM_THE_RIGHT.test(language));

/** The keys as a list or a tooltip names them. */
export const DIRECTION_KEYS: Readonly<Record<Direction, KeyChord>> = {
    Rtl: ['ctrl', 'ShiftRight'],
    Ltr: ['ctrl', 'ShiftLeft'],
};

/** `title` with the key behind it: `Right to left (Ctrl+Right Shift)`. A Mac
 *  has none. */
export const withDirectionKey = (title: string, to: Direction, apple = onApple()): string =>
    apple ? title : t('{what} ({keys})', { what: title, keys: chordLabel(DIRECTION_KEYS[to], apple) });
