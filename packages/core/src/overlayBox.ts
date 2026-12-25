/** Where a box lies: its left upper corner and its size, in CSS px. */
export interface OverlayBox {
    x: number;
    y: number;
    w: number;
    h: number;
}

/** The unit browsers lay boxes out in; what is smaller they cut off. */
const UNIT = 1 / 64;
const edge = (at: number): number => Math.round(at / UNIT) * UNIT;

/**
 * A box over the page as CSS.
 *
 * A highlight is drawn in pieces, one for each run of a line and one for each
 * line. Two pieces that touch have ONE edge: given as a corner and a size, each
 * cut off for itself, the edges came out a 64th of a pixel apart, and where a
 * pixel was split there the page showed as a white hairline in the highlight.
 * So the edges are what is rounded, and the size is what lies between them.
 */
export function boxStyle(r: OverlayBox): Record<'left' | 'top' | 'width' | 'height', string> {
    const [left, top] = [edge(r.x), edge(r.y)];
    return {
        left: `${left}px`,
        top: `${top}px`,
        width: `${edge(r.x + r.w) - left}px`,
        height: `${edge(r.y + r.h) - top}px`,
    };
}
