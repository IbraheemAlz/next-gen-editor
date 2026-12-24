/**
 * pageSizes — the paper sizes of Layout > Size and of Page Setup (issue
 * #998): the sheets Word writes for these names (`<w:pgSz>`, twentieths of a
 * point). Points, DOM-free. A sheet is written UPRIGHT; which way a page lies
 * is its orientation.
 */
import type { PageOrientation } from '@nge/core';
import { measureLabel, sameLength } from './measure';

export interface Paper {
    width: number;
    height: number;
}

const twips = (width: number, height: number): Paper => ({
    width: width / 20,
    height: height / 20,
});

export const LETTER = twips(12240, 15840);

export const PAGE_SIZES: readonly { id: string; label: string; paper: Paper }[] = [
    { id: 'letter', label: 'Letter', paper: LETTER },
    { id: 'tabloid', label: 'Tabloid', paper: twips(15840, 24480) },
    { id: 'legal', label: 'Legal', paper: twips(12240, 20160) },
    { id: 'statement', label: 'Statement', paper: twips(7920, 12240) },
    { id: 'executive', label: 'Executive', paper: twips(10440, 15120) },
    { id: 'a3', label: 'A3', paper: twips(16838, 23811) },
    { id: 'a4', label: 'A4', paper: twips(11906, 16838) },
    { id: 'a5', label: 'A5', paper: twips(8391, 11906) },
    { id: 'b4-jis', label: 'B4 (JIS)', paper: twips(14570, 20636) },
    { id: 'b5-jis', label: 'B5 (JIS)', paper: twips(10318, 14570) },
];

export function upright(page: Paper): Paper {
    return page.width > page.height ? { width: page.height, height: page.width } : page;
}

/** The sheet as a page of this orientation. */
export function laid(paper: Paper, orientation: PageOrientation): Paper {
    const { width, height } = upright(paper);
    return orientation === 'Landscape' ? { width: height, height: width } : { width, height };
}

/** The same sheet, whichever way the two lie. */
export function samePaper(a: Paper, b: Paper): boolean {
    const [x, y] = [upright(a), upright(b)];
    return sameLength(x.width, y.width) && sameLength(x.height, y.height);
}

/** Files round a sheet differently (A4 is 595 x 842 pt in many); no two sizes
 *  of the list are this close. */
const SAME_SIZE_PT = 1;

/** The id of the size a page has, however it lies; `undefined`: none of
 *  them. */
export function pageSizeOf(page: Paper): string | undefined {
    const { width, height } = upright(page);
    const near = (a: number, b: number) => Math.abs(a - b) < SAME_SIZE_PT;
    return PAGE_SIZES.find(({ paper }) => near(paper.width, width) && near(paper.height, height))
        ?.id;
}

/** `8.5" x 11"`. */
export function paperLabel({ width, height }: Paper): string {
    return `${measureLabel(width, 'in')} x ${measureLabel(height, 'in')}`;
}
