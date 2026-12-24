/**
 * keepInWindow — a popover hangs from its button, and the button can stand at
 * the window's edge: move the box back inside. A box wider than the window
 * starts at its leading edge. The one rule for menus (`createMenu`), the
 * ribbon's "…" popovers and every other box a toolbar button opens.
 */

/** The box keeps this far from the window's edges, CSS px. */
const EDGE = 8;

/** How far along the line a box from `left` to `right` moves so that it stands
 *  inside a window `width` wide. */
export function shiftInto(left: number, right: number, width: number, rtl: boolean): number {
    const least = EDGE - left;
    const most = width - EDGE - right;
    if (least > most) return rtl ? most : least;
    return Math.min(Math.max(0, least), most);
}

export function keepInWindow(box: HTMLElement): void {
    box.style.translate = '';
    const { left, right } = box.getBoundingClientRect();
    const rtl = getComputedStyle(box).direction === 'rtl';
    const by = shiftInto(left, right, document.documentElement.clientWidth, rtl);
    if (by !== 0) box.style.translate = `${by}px`;
}
