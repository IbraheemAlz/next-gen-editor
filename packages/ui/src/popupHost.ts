/**
 * popupHost — whether what a menu or a box hangs from is in sight. A row of the
 * ribbon stays mounted when another tab opens or the ribbon folds: a popup open
 * in it would come back with it, and until then take the next Escape unseen.
 */
import { createContext, createEffect, on, useContext, type Accessor } from 'solid-js';

export const PopupHost = createContext<Accessor<boolean>>();

/** Call in a popup's setup: `close` runs when its host goes out of sight. */
export function closeWithHost(close: () => void): void {
    const inSight = useContext(PopupHost);
    if (inSight === undefined) return;
    createEffect(on(inSight, (yes) => !yes && close(), { defer: true }));
}
