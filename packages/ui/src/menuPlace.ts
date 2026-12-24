/**
 * menuPlace — where a list that hangs from no button goes (issue #1185): the
 * page's menu at the pointer or the caret, and the list of one of its rows.
 * Towards the end of the line and down, as every menu; to the other side where
 * the window ends; and inside the window whatever happens.
 */

/** What the list belongs to: a point, the caret, a row. CSS px of the window. */
export interface Anchor {
    readonly left: number;
    readonly right: number;
    readonly top: number;
    readonly bottom: number;
}

interface Size {
    readonly width: number;
    readonly height: number;
}

/** The list keeps this far from the window's edges. */
const EDGE = 8;

const inside = (at: number, size: number, room: number): number =>
    Math.max(EDGE, Math.min(at, room - EDGE - size));

function across(a: Anchor, width: number, room: number, rtl: boolean): number {
    const [end, start] = rtl ? [a.left - width, a.right] : [a.right, a.left - width];
    const fits = (x: number) => x >= EDGE && x + width <= room - EDGE;
    return !fits(end) && fits(start) ? start : inside(end, width, room);
}

/** Under the anchor, or above it. */
export function under(a: Anchor, list: Size, view: Size, rtl: boolean) {
    const above = a.top - list.height;
    const fits = a.bottom + list.height <= view.height - EDGE;
    return {
        left: across(a, list.width, view.width, rtl),
        top: fits || above < EDGE ? inside(a.bottom, list.height, view.height) : above,
    };
}

/** Beside the anchor, from its top. */
export function beside(a: Anchor, list: Size, view: Size, rtl: boolean) {
    return {
        left: across(a, list.width, view.width, rtl),
        top: inside(a.top, list.height, view.height),
    };
}

/** Puts `list`, whatever its stylesheet hangs it from, where `rule` says. */
export function placeList(list: HTMLElement, a: Anchor, rule: typeof under): void {
    Object.assign(list.style, { position: 'fixed', inset: 'auto' });
    const view = { width: document.documentElement.clientWidth, height: window.innerHeight };
    const rtl = getComputedStyle(list).direction === 'rtl';
    const { left, top } = rule(a, list.getBoundingClientRect(), view, rtl);
    list.style.left = `${left}px`;
    list.style.top = `${top}px`;
}
