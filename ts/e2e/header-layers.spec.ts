import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { clientPoint, pixels } from './helpers/images';
import { docxPackage, floatingPictureRun, png, REL, sectPr } from './helpers/picture-docx';
import { openDocx } from './helpers/tables';

/* Issue #1009 — a letterhead: whatever a header puts "in front of text" lies
 * under the text of the page, which stays readable and takes the click. */

const INCH = 914_400;
/** Over the first line of the page's text, 3 x 1 inches at (1, 1). */
const PICTURE = { x: INCH, y: INCH, cx: 3 * INCH, cy: INCH, id: 7 };

/** How many of the picture's places are dark (a letter) and red (itself). */
async function seen(page: Page): Promise<{ dark: number; red: number }> {
    const places = Array.from({ length: 600 }, (_, i) => ({
        x: 96 + 288 * (((i % 40) + 0.5) / 40),
        y: 96 + 96 * ((Math.floor(i / 40) + 0.5) / 15),
    }));
    const colours = await pixels(page, places);
    const count = (is: (r: number, g: number, b: number) => boolean) =>
        colours.filter((px) => is(px?.[0] ?? 0, px?.[1] ?? 0, px?.[2] ?? 0)).length;
    return {
        dark: count((r, g, b) => r < 60 && g < 60 && b < 60),
        red: count((r, g, b) => r > 180 && g < 70 && b < 70),
    };
}

test('the text of the page is read and clicked over a picture of its header', async ({ page }) => {
    await boot(page);
    const line =
        '<w:p><w:r><w:rPr><w:b/><w:sz w:val="80"/></w:rPr><w:t>HHHHHH</w:t></w:r></w:p>';
    await openDocx(
        page,
        'letterhead.docx',
        docxPackage({
            body: line + sectPr(1440, '<w:headerReference w:type="default" r:id="rId9"/>'),
            docRels: [['rId9', `${REL}header`, 'header1.xml']],
            header: {
                xml: `<w:p>${floatingPictureRun('rId1', PICTURE)}<w:r><w:t>Head</w:t></w:r></w:p>`,
                rels: [['rId1', `${REL}image`, 'media/image1.png']],
            },
            media: [['word/media/image1.png', png(60, 20, [208, 32, 32])]],
        }),
    );
    await settle(page);
    await expect.poll(async () => (await seen(page)).red, { timeout: 15_000 }).toBeGreaterThan(150);
    expect((await seen(page)).dark).toBeGreaterThan(20);

    /* Behind the third letter, on the picture: the caret is in the text. */
    const at = await clientPoint(page, 96 + 125, 96 + 30);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    await page.keyboard.type('x');
    await settle(page);
    expect(await documentText(page)).toMatch(/^H+xH+$/);
});
