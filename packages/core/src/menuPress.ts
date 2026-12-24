/* Issue #1239 — the press that asks for the menu of what is under it: the right
 * button, on a Mac Control with the first one too. The browser sends the same
 * `contextmenu` behind both, but the press and its release name the button that
 * is down. */
import { onApple } from './formatShortcuts';

export const forMenu = (
    e: { readonly button: number; readonly ctrlKey: boolean },
    apple = onApple(),
): boolean => e.button === 2 || (apple && e.button === 0 && e.ctrlKey);
