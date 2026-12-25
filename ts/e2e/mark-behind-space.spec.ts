import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { caret, ink, keys, open, picture, spoken, type, withPictures } from './helpers/arabic';
import { docxPackage, sectPr } from './helpers/picture-docx';

/* Issue #1311 - a line ends at the space in front of a mark ("word !",
 * "العالم ؛."): what has no room beside the word goes to the next line, the
 * word and the other marks stay where they are. */

/** One cell with a text width of `points`, without margins. */
const narrow = (points: number, rtl: boolean): Uint8Array => {
    const width = Math.round(points * 20);
    const none = ['left', 'right'].map((side) => `<w:${side} w:w="0" w:type="dxa"/>`).join('');
    return docxPackage({
        body:
            `<w:tbl><w:tblPr>${rtl ? '<w:bidiVisual/>' : ''}<w:tblW w:w="${width}" w:type="dxa"/>` +
            `<w:tblLayout w:type="fixed"/><w:tblCellMar>${none}</w:tblCellMar></w:tblPr>` +
            `<w:tblGrid><w:gridCol w:w="${width}"/></w:tblGrid><w:tr><w:tc><w:tcPr>` +
            `<w:tcW w:w="${width}" w:type="dxa"/></w:tcPr>` +
            `<w:p>${rtl ? '<w:pPr><w:bidi/></w:pPr>' : ''}</w:p></w:tc></w:tr></w:tbl><w:p/>` +
            sectPr(1440),
    });
};

const height = async (page: Page): Promise<number> => (await caret(page))!.y;

/** How wide `word` is, in points, at 100 % and one device pixel to a CSS one. */
async function widthOf(page: Page, word: string, rtl: boolean): Promise<number> {
    const look = rtl ? '<w:rPr><w:rtl/></w:rPr>' : '';
    const body = `<w:p><w:r>${look}<w:t>${word}</w:t></w:r></w:p>${sectPr(1440)}`;
    await open(page, docxPackage({ body }));
    await keys(page, 'Control+Home');
    const start = (await caret(page))!.x;
    await keys(page, 'End');
    return (Math.abs((await caret(page))!.x - start) * 72) / 96;
}

for (const [word, marks, next, rtl] of [
    ['word', '!', 'more', false],
    ['العالم', '؛.', 'هنا', true],
] as const) {
    test(`«${word} ${marks}» in a cell as wide as the word`, async ({ page }) => {
        test.setTimeout(120_000);
        await withPictures(page);
        await boot(page);
        const width = await widthOf(page, word, rtl);
        await open(page, narrow(width + 1.5, rtl));
        await keys(page, 'Control+Home');

        await type(page, word);
        const first = await height(page);
        await type(page, ' ');
        expect(await height(page), 'the space hangs behind the word').toBe(first);
        const lines: number[] = [];
        for (const mark of marks) {
            await type(page, mark);
            lines.push(await height(page));
        }
        expect(new Set(lines).size, 'the marks stand side by side').toBe(1);
        expect(lines[0], 'below the word').toBeGreaterThan(first + 5);
        expect(await spoken(page)).toEqual([`${rtl ? 'rtl' : 'ltr'}: ${word} ${marks}`, 'ltr: ']);

        /* The picture: the marks and nothing else on the second line. */
        const { x, y, h } = (await caret(page))!;
        const second = { left: x - 40, right: x + 40, top: y + 1, bottom: y + h - 1 };
        const inkOf = async (): Promise<number> =>
            (await ink(page, second)).reduce((sum, shape) => sum + shape.black, 0);
        const both = await inkOf();
        expect(both).toBeGreaterThan(0);
        const shown = (await picture(page))!;
        await keys(page, ...[...marks].map(() => 'Backspace'));
        expect(await height(page), 'without its marks the word has one line').toBe(first);
        expect(await inkOf()).toBe(0);
        await type(page, marks);
        expect((await picture(page))!.equals(shown), 'the same page again').toBe(true);

        /* A word goes on behind the marks where it has room, else below. */
        await type(page, ` ${next}`);
        expect(await height(page)).toBeGreaterThan(first + 5);
        await keys(page, 'Control+Home', 'End');
        expect(await height(page), 'End stays on the line of the word').toBe(first);
    });
}
