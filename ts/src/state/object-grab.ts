/* Issue #167 — press and drag in one go.
 *
 * What moves an object is the overlay over the SELECTED one
 * (`ImageHandlesOverlay`); the press on one that is not selected yet lands on
 * the canvas, which selects it. The canvas hands that press on here, so the
 * object follows the pointer without a second press. */

/** Takes hold of the selected object with the pointer that pressed it. */
export type Grab = (press: PointerEvent) => void;

const overlays = new Map<number, Grab>();

/** The overlay of a page says how it takes hold. Returns the way back. */
export function onGrab(pageIdx: number, grab: Grab): () => void {
    overlays.set(pageIdx, grab);
    return () => {
        if (overlays.get(pageIdx) === grab) overlays.delete(pageIdx);
    };
}

/** `press`, on a page's canvas, has just selected an object. */
export function grabSelected(pageIdx: number, press: PointerEvent): void {
    overlays.get(pageIdx)?.(press);
}
