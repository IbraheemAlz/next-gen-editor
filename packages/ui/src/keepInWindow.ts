/**
 * keepInWindow — a popover hangs from its button, and the button can stand at
 * the window's edge: move the box back inside. A box larger than the window
 * starts at its leading edge, and one that is higher scrolls (issue #1184: at
 * 150 % zoom the last entries of a long menu lay under the edge, out of reach
 * of the mouse). The one rule for menus (`createMenu`), the ribbon's "…"
 * popovers and every other box a toolbar button opens.
 */

/** The box keeps this far from the window's edges, CSS px. */
const EDGE = 8;

/** How far along one axis a box from `from` to `to` moves so that it stands
 *  inside a window `room` long. */
export function shiftInto(from: number, to: number, room: number, fromEnd: boolean): number {
    const least = EDGE - from;
    const most = room - EDGE - to;
    if (least > most) return fromEnd ? most : least;
    return Math.min(Math.max(0, least), most);
}

/** The box as its sheet has it. */
function letGo(box: HTMLElement): void {
    Object.assign(box.style, { translate: '', maxHeight: '', overflowY: '' });
    delete box.dataset['scrolls'];
}

export function keepInWindow(box: HTMLElement): void {
    const { scrollTop } = box;
    letGo(box);
    /* A list that scrolls cuts off what stands beside it: the list of one of
       its rows opens under the row instead (`Menu.css`). */
    if (box.parentElement?.closest('.nge-menu[data-scrolls]')) {
        box.scrollIntoView({ block: 'nearest' });
        return;
    }
    const { clientWidth, clientHeight } = document.documentElement;
    const room = clientHeight - 2 * EDGE;
    if (box.getBoundingClientRect().height > room) {
        box.dataset['scrolls'] = '';
        Object.assign(box.style, { maxHeight: `${room}px`, overflowY: 'auto' });
        box.scrollTop = scrollTop;
    }
    const { left, right, top, bottom } = box.getBoundingClientRect();
    const rtl = getComputedStyle(box).direction === 'rtl';
    const across = shiftInto(left, right, clientWidth, rtl);
    const down = shiftInto(top, bottom, clientHeight, false);
    if (across !== 0 || down !== 0) box.style.translate = `${across}px ${down}px`;
}

/** The same for as long as the box is open: the window can change under it, and
 *  what it shows (colours, equations) can come after it opened. The answer
 *  ends it. */
export function staysInWindow(box: HTMLElement): () => void {
    const place = () => keepInWindow(box);
    place();
    let frame = 0;
    /* In the next frame: a box that answers a change of its size with another
       one in the same frame is an error of the page. */
    const grown = new ResizeObserver(() => (frame = requestAnimationFrame(place)));
    grown.observe(box);
    window.addEventListener('resize', place);
    return () => {
        cancelAnimationFrame(frame);
        grown.disconnect();
        window.removeEventListener('resize', place);
        letGo(box);
    };
}
