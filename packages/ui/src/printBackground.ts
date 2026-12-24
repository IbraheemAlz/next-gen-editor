/**
 * printBackground - issue #937: whether a print has the page's colour (Word's
 * "Print background colors and images"). Paper stays white until the user wants
 * it otherwise, as in Word; an exported PDF always has the colour, like the
 * screen.
 *
 * The choice is this browser's (`browserStore`), for every document.
 */
import { createSignal, type Accessor } from 'solid-js';
import { keep, kept } from './browserStore';

const KEY = 'nge.print-background';

/** The stored text, read: anything but a yes is a no. */
export function readPrintBackground(stored: string | null): boolean {
    return stored === 'on';
}

const [on, setOn] = createSignal(readPrintBackground(kept('local', KEY)));

/** The user's choice. */
export const printsBackground: Accessor<boolean> = on;

export function choosePrintBackground(next: boolean): void {
    setOn(next);
    keep('local', KEY, next ? 'on' : undefined);
}
