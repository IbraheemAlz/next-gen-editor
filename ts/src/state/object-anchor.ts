/* Issue #1261 — with the formatting marks shown, a small anchor stands beside
 * the paragraph a selected floating object belongs to, as in Word: moved, cut or
 * deleted with it. Where, on the page. */
import type { BridgeSectionGeometry } from '@nge/core';

/** The side of the anchor and its distance from the text, CSS px. */
export const ANCHOR = 16;
const GAP = 6;

type TextArea = Pick<
    BridgeSectionGeometry,
    | 'width_pt'
    | 'margin_left_pt'
    | 'margin_right_pt'
    | 'text_left_pt'
    | 'text_width_pt'
    | 'cols'
    | 'direction'
    | 'mirror_margins'
>;

/** Where the column that holds `x` begins and ends; points from the page's left
 *  edge. */
function columnAt(area: TextArea, x: number): { left: number; right: number } {
    const rtl = area.direction === 'Rtl';
    const start = area.text_left_pt ?? area.margin_left_pt;
    const width = area.width_pt - area.margin_left_pt - area.margin_right_pt;
    const end = start + (area.text_width_pt ?? width);
    let left = rtl ? end : start;
    let column = { left: start, right: end };
    let best = Infinity;
    for (const { width_pt, space_pt } of area.cols ?? []) {
        if (rtl) left -= width_pt;
        const here = { left, right: left + width_pt };
        const away = Math.max(here.left - x, x - here.right, 0);
        if (away < best) [best, column] = [away, here];
        left += rtl ? -space_pt : width_pt + space_pt;
    }
    return column;
}

/** The anchor's top left corner on a page `pageWidth` CSS px wide. `line` is the
 *  caret's place in the paragraph, on that page; `rtl`: it reads from the right,
 *  where the anchor stands then. */
export function anchorPlace(
    area: TextArea,
    line: { x: number; y: number; h: number },
    rtl: boolean,
    pageWidth: number,
): { x: number; y: number } {
    const scale = pageWidth / area.width_pt;
    const { left, right } = columnAt(area, line.x / scale);
    const last = pageWidth - ANCHOR;
    /* Which margin is the wide one is not told for mirrored pages: at the edge
       it is beside the text on both. */
    const edge = area.mirror_margins ? (rtl ? last : 0) : undefined;
    const x = edge ?? (rtl ? right * scale + GAP : left * scale - GAP - ANCHOR);
    return { x: Math.min(Math.max(x, 0), last), y: line.y + (line.h - ANCHOR) / 2 };
}
