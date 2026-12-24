/**
 * paperSizes — Layout > Size (issue #863): the papers Word offers, and which
 * of them a page is. Points, DOM-free.
 *
 * The sides are what Word writes in `<w:pgSz>`, twentieths of a point: A4 is
 * 11906 x 16838, 210 mm x 297 mm as near as a file can say it.
 */
export interface Sides {
    readonly width: number;
    readonly height: number;
}

/** Its sides are those of the upright sheet. */
export interface Paper extends Sides {
    readonly id: string;
    readonly label: string;
}

const paper = (id: string, label: string, widthTwips: number, heightTwips: number): Paper => ({
    id,
    label,
    width: widthTwips / 20,
    height: heightTwips / 20,
});

export const PAPERS: readonly Paper[] = [
    paper('letter', 'Letter', 12240, 15840),
    paper('legal', 'Legal', 12240, 20160),
    paper('statement', 'Statement', 7920, 12240),
    paper('executive', 'Executive', 10440, 15120),
    paper('tabloid', 'Tabloid', 15840, 24480),
    paper('a3', 'A3', 16838, 23811),
    paper('a4', 'A4', 11906, 16838),
    paper('a5', 'A5', 8391, 11906),
    paper('b4-jis', 'B4 (JIS)', 14570, 20636),
    paper('b5-jis', 'B5 (JIS)', 10318, 14570),
];

/** Word rounds the sides of its papers one way and other writers another:
 *  half a point away it is still that paper. */
const NEAR_PT = 0.5;

/** The paper of a page, whichever way it lies; `undefined` for a size of its
 *  own. */
export const paperOf = (page: Sides): Paper | undefined =>
    PAPERS.find((p) => within(p, page, NEAR_PT));

/** Is it the same sheet, whichever way it lies? The file stores twentieths of
 *  a point: closer than that is the same. */
export const samePaper = (a: Sides, b: Sides): boolean => within(a, b, 0.05);

function within(a: Sides, b: Sides, pt: number): boolean {
    const near = (x: number, y: number) => Math.abs(x - y) < pt;
    return (
        near(Math.min(a.width, a.height), Math.min(b.width, b.height)) &&
        near(Math.max(a.width, a.height), Math.max(b.width, b.height))
    );
}
