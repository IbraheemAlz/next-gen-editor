/**
 * pageSide — issue #611: the pages of a document with mirrored margins
 * (`<w:mirrorMargins/>`) are the two sides of its leaves. An even one is bound
 * at its right edge and has the two side margins the other way round; the
 * engine reports those of an odd page wherever the caret is.
 */

/** Is the `sheet`-th page (from 1) an even one? `first` is the number of the
 *  first. Odd and even take turns to the end: where a section starts its count
 *  over, the layout leaves a side empty for it (issue #876). */
export const isEvenPage = (sheet: number, first: number): boolean => (sheet + first) % 2 !== 0;

/** Where the text begins, from the left edge of a page `width` wide, when it
 *  begins at `left` on an odd one and is `text` wide. */
export const textLeftOn = (even: boolean, width: number, left: number, text: number): number =>
    even ? width - left - text : left;
