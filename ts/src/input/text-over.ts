/* Issue #123 - the letters over a picture, a shape or a text box behind the
 * text are the text's, also while the object is selected and its overlay lies
 * over the page. Pure geometry; no DOM, unit-tested. */

import { alongFrame, type FrameRect } from './picture-frame';

/** What takes hold of an object: its frame `r`, turned by `degrees`, without
 *  the lines of text over it (upright, in the space of `r`), as the CSS
 *  `clip-path` of the turned box. A press in a line falls through to the page.
 *  `undefined` where no text stands over it: the whole frame. */
export function holdBeside(
    r: FrameRect,
    degrees: number,
    lines: readonly FrameRect[],
): string | undefined {
    if (lines.length === 0) return undefined;
    const corner = (x: number, y: number): string => {
        const p = alongFrame(x - (r.x + r.w / 2), y - (r.y + r.h / 2), degrees);
        return `${(p.dx + r.w / 2).toFixed(2)}px ${(p.dy + r.h / 2).toFixed(2)}px`;
    };
    /* One line drawn round the frame and, from its first corner, round every
       hole: what lies in both is out (`evenodd`). */
    const start = '0 0';
    const points = [start, '100% 0', '100% 100%', '0 100%', start];
    for (const l of lines) {
        const first = corner(l.x, l.y);
        points.push(
            first,
            corner(l.x + l.w, l.y),
            corner(l.x + l.w, l.y + l.h),
            corner(l.x, l.y + l.h),
            first,
            start,
        );
    }
    return `polygon(evenodd, ${points.join(', ')})`;
}
