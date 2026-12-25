import { expect, test, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { openFile, pdfFonts } from './helpers/files';
import { caretBox } from './helpers/images';
import { documentOf } from './helpers/made-font';

/* Issue #474 - Calibri is drawn with Carlito, whose bold and italic letters are
 * as wide as Calibri's own. Their files come with the text that needs them. */

const INPUT = 'textarea[data-nge-hidden-input]';
const TEXT = 'Hamburg illiterate minimum';
const line = (looks: string) =>
    '<w:p><w:r><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/>' +
    `${looks}<w:sz w:val="56"/></w:rPr><w:t>${TEXT}</w:t></w:r></w:p>`;

/** How wide the line of the caret is. */
async function lineWidth(page: Page): Promise<number> {
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return (await caretBox(page))!.x - from;
}

test('bold and italic Calibri has the letters of the files, on the page and in a PDF', async ({
    page,
}) => {
    const files: string[] = [];
    page.on('request', (r) => {
        const name = /fonts\/(Carlito-\w+)\.ttf/.exec(r.url())?.[1];
        if (name) files.push(name);
    });
    await boot(page);
    expect(files, 'none of them at the start').toEqual(['Carlito-Regular']);
    await openFile(page, documentOf(['', '<w:b/>', '<w:i/>', '<w:b/><w:i/>'].map(line).join('')));
    expect(files.slice(1).sort()).toEqual(['Carlito-Bold', 'Carlito-BoldItalic', 'Carlito-Italic']);

    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    const widths = [await lineWidth(page)];
    for (let i = 0; i < 3; i += 1) {
        await page.keyboard.press('ArrowDown');
        widths.push(await lineWidth(page));
    }
    const [plain, bold, italic, both] = widths as [number, number, number, number];
    /* By the files 23501, 24089, 23561 and 24222 of 2048 to the em. A thickened
     * or slanted letter keeps its width. */
    expect(bold - plain, 'bold letters are wider').toBeGreaterThan(3);
    expect(both - italic).toBeGreaterThan(3);
    expect(Math.abs(italic - plain), 'and italic ones are not the plain ones').toBeGreaterThan(0.5);
    expect((await pdfFonts(page)).sort()).toEqual([
        'carlito',
        'carlito:bold',
        'carlito:bold-italic',
        'carlito:italic',
    ]);
});
