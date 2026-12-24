/** The width of the border editor's pen, in eighths of a point (`w:sz`). */

/* Issues #503 / #926 — Word draws a line from 1/4 pt to 12 pt (`w:sz` 2..=96
   eighths of a point); the engine refuses a drawn stroke outside it
   (`OutOfRange`, `engine::border_bounds`). */
export const MIN_BORDER_EIGHTH_PT = 2;
export const MAX_BORDER_EIGHTH_PT = 96;
/** Word's 1/2 pt. */
export const DEFAULT_BORDER_EIGHTH_PT = 4;

/** What the pen draws for the number in the width box, which may be half
 *  typed ("1" on the way to 12) or empty. */
export function penWidth(typed: number): number {
    if (!Number.isFinite(typed)) return DEFAULT_BORDER_EIGHTH_PT;
    return Math.min(MAX_BORDER_EIGHTH_PT, Math.max(MIN_BORDER_EIGHTH_PT, Math.round(typed)));
}
