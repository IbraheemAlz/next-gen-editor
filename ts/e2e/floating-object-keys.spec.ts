import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { clickRect, images, insertPng, waitForImages, GREEN } from './helpers/images';
import { saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { outline, savedXml } from './helpers/outline';
import { wrapText } from './helpers/picture-tools';

/* Issue #987 — a floating picture, text box or watermark is anchored in a
 * paragraph, and nothing shows at that place. Home and Delete, or the arrows
 * and Backspace, take the letters and leave the object. Real keys, the saved
 * document. */

test.use({ viewport: { width: 1280, height: 1000 } });

const lines = async (page: Page): Promise<string[]> => outline(await savedXml(page));

/** Two paragraphs, the second with a floating picture at its start and the
 *  caret behind it. */
async function pictureBeside(page: Page, before: string, text: string): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.type(before);
    await page.keyboard.press('Enter');
    await insertPng(page, GREEN);
    await waitForImages(page, 1);
    await page.keyboard.type(text);
    await settle(page);
    const [picture] = await waitForImages(page, 1);
    await clickRect(page, picture!.rect);
    await wrapText(page, 'Square');
    await expect.poll(async () => ((await images(page))[0] as Framed).floating).toBe(true);
    await page.keyboard.press('Control+End');
    await settle(page);
    expect(await lines(page)).toEqual([before, `[picture]${text}`]);
}

for (const [direction, before, text, first] of [
    ['left to right', 'Before', 'Head', 'H'],
    ['right to left', 'قبله', 'رأس', 'ر'],
] as const) {
    test(`the keys at a line's start leave the picture beside it, ${direction}`, async ({ page }) => {
        await pictureBeside(page, before, text);
        const rest = text.slice(first.length);
        const [onward, back] = direction === 'left to right' ? ['Right', 'Left'] : ['Left', 'Right'];

        await page.keyboard.press('Home');
        await page.keyboard.press('Delete');
        await expect.poll(() => lines(page)).toEqual([before, `[picture]${rest}`]);
        await page.keyboard.press('Control+z');
        await expect.poll(() => lines(page)).toEqual([before, `[picture]${text}`]);

        /* The same letter, selected first. */
        await page.keyboard.press('Home');
        await page.keyboard.press(`Shift+Arrow${onward}`);
        await page.keyboard.press('Delete');
        await expect.poll(() => lines(page)).toEqual([before, `[picture]${rest}`]);
        await page.keyboard.press('Control+z');

        /* One step on and one back is the line's start again: Backspace
         * joins the paragraphs. */
        await page.keyboard.press('Home');
        await page.keyboard.press(`Arrow${onward}`);
        await page.keyboard.press(`Arrow${back}`);
        await page.keyboard.press('Backspace');
        await expect.poll(() => lines(page)).toEqual([`${before}[picture]${text}`]);
        await expect.poll(async () => (await images(page)).length).toBe(1);
        await page.keyboard.press('Control+z');
        await expect.poll(() => lines(page)).toEqual([before, `[picture]${text}`]);

        /* The picture itself goes when it is the one selected. */
        await clickRect(page, (await images(page))[0]!.rect);
        await page.keyboard.press('Delete');
        await expect.poll(() => lines(page)).toEqual([before, text]);
    });
}

test('Delete in a header leaves the watermark that is anchored there', async ({ page }) => {
    await boot(page);
    await openTab(page, 'Layout');
    await (await ribbonTool(page, 'Layout', 'Watermark')).click();
    await page.getByRole('menuitemradio', { name: 'DRAFT' }).click();
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await page.mouse.dblclick(card.x + card.width / 2, card.y + 30);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await page.keyboard.press('Delete');
    await page.keyboard.press('Backspace');
    await page.keyboard.type('Head');
    await page.keyboard.press('Home');
    await page.keyboard.press('Delete');
    await page.keyboard.press('Escape');

    const saved = await saveFile(page);
    const rels = readZipEntry(saved, 'word/_rels/document.xml.rels');
    const header = readZipEntry(saved, `word/${/Target="(header[^"]+)"/.exec(rels)?.[1]}`);
    expect(header).toContain('PowerPlusWaterMarkObject');
    /* The text alone: the paragraph names the style "Header". */
    const text = header.replace(/<[^>]+>/g, '');
    expect(text).toContain('ead');
    expect(text).not.toContain('Head');
});
