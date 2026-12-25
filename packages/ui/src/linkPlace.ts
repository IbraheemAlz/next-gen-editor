/* Where a link is on its page card, for its card (issue #846), and a note's
 * number, for its tip (issue #133); the words for a link that leads nowhere. */
import { deviceRatioFor, type EditorState, type LinkDestination, type LinkInfo } from '@nge/core';
import { t } from './language';

/** CSS px of a page card. */
export interface LinkBox {
    readonly x: number;
    readonly y: number;
    readonly w: number;
    readonly h: number;
}

/** The page card an event fell in. */
export const pageOf = (target: EventTarget | null): HTMLElement | undefined =>
    (target instanceof Element && target.closest<HTMLElement>('[data-page-index]')) || undefined;

/** The part of `link` on the line the engine answered for, on the page card
 *  `on`; `undefined` when it is on another page. */
export function linkBox(
    state: EditorState,
    on: HTMLElement,
    link: Pick<LinkInfo, 'rect'> | undefined,
): LinkBox | undefined {
    if (link?.rect === undefined) return undefined;
    const idx = Number(on.dataset['pageIndex']);
    const geo = state.pageGeometry();
    const top = geo.tops[idx] ?? (idx === 0 ? 0 : undefined);
    const height = geo.heights[idx] ?? Number.POSITIVE_INFINITY;
    const { x, y, w, h } = link.rect;
    if (top === undefined || y < top || y >= top + height) return undefined;
    const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
    return { x: x / ratio, y: (y - top) / ratio, w: w / ratio, h: h / ratio };
}

/** Whether the point (CSS px of the page card) is on the link. */
export const onBox = (box: LinkBox, x: number, y: number): boolean =>
    x >= box.x && x <= box.x + box.w && y >= box.y && y <= box.y + box.h;

/** Where the visible part of `el` ends (client px). */
function visibleBottom(el: HTMLElement): number {
    let bottom = window.innerHeight;
    for (let up = el.parentElement; up; up = up.parentElement) {
        if (getComputedStyle(up).overflowY === 'visible') continue;
        bottom = Math.min(bottom, up.getBoundingClientRect().bottom);
    }
    return bottom;
}

/** How far from a selected picture (CSS px), so that its handles and the knob
 *  that turns it stay free (issue #894). */
export const PICTURE_ROOM = { below: 10, above: 36 };

/** Where `el` goes: under the link; above it when the view ends there, and
 *  never past the page's right edge (in a right-to-left text most links
 *  start there). `room` is how far from it. */
export function placeBy(
    on: HTMLElement,
    box: LinkBox,
    el: HTMLElement,
    room = { below: 0, above: 0 },
): { x: number; y: number } {
    const below = box.y + box.h + room.below;
    const end = on.getBoundingClientRect().top + below + el.offsetHeight;
    return {
        x: Math.max(0, Math.min(box.x, on.clientWidth - el.offsetWidth)),
        y: end > visibleBottom(on) ? box.y - room.above - el.offsetHeight : below,
    };
}

/** Why a link cannot be followed; `undefined` when it can. */
export function deadLink(to: LinkDestination): string | undefined {
    switch (to.type) {
        case 'MISSING':
            return t('This place is not in the document');
        case 'BLOCKED':
            return t('This address cannot be opened from here');
        default:
            return undefined;
    }
}
