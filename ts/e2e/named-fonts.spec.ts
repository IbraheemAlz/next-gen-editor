import { test, expect, type Page } from '@playwright/test';
import { cairoComesLater, forText } from './helpers/cairo';
import { boot, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { crash, snapshotted } from './helpers/event-log';
import { openFile } from './helpers/files';
import { caretBox } from './helpers/images';

/* Issue #1196 - a font whose file is not loaded at the start, as Cairo was: a
 * document written in it opened in another font until somebody picked it for a
 * text by hand, and changed its font again after a crash. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** How often the file of Cairo was fetched for text. */
function watchCairo(page: Page): () => number {
    let count = 0;
    page.on('request', (r) => {
        if (forText(r) && r.url().endsWith('/Cairo-Regular.ttf')) count += 1;
    });
    return () => count;
}

/** Open a line of text in `family`, of letters that differ in width between the
 *  fonts here. */
async function openIn(page: Page, family: string): Promise<void> {
    const fonts = `<w:rFonts w:ascii="${family}" w:hAnsi="${family}" w:cs="${family}"/>`;
    const run = `<w:r><w:rPr>${fonts}<w:sz w:val="28"/></w:rPr><w:t>aaaa eeee aaaa eeee</w:t></w:r>`;
    await openFile(page, {
        name: 'line.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(storedDocx(documentXml(`<w:p>${run}</w:p>`))),
    });
}

/** How wide the line is in the font it is drawn in. */
async function lineWidth(page: Page): Promise<number> {
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return (await caretBox(page))!.x - from;
}

const fontList = (page: Page) => page.getByRole('combobox', { name: 'Font family' });

test('a document written in Cairo opens in Cairo, and stays in it after a crash', async ({
    page,
}) => {
    const fetched = watchCairo(page);
    await cairoComesLater(page);
    await boot(page);
    expect(fetched(), 'never at the start').toBe(0);
    await openIn(page, 'Cairo');
    const opened = await lineWidth(page);
    expect(fetched(), 'nobody picked it').toBe(1);
    await expect(fontList(page)).toHaveValue('cairo');

    await snapshotted(page);
    await crash(page);
    expect(await lineWidth(page), 'restored').toBeCloseTo(opened, 1);

    await openIn(page, 'Liberation Sans');
    const other = await lineWidth(page);
    expect(Math.abs(opened - other), 'letters of another width').toBeGreaterThan(5);
    await page.keyboard.press('ControlOrMeta+a');
    await fontList(page).selectOption('cairo');
    expect(await lineWidth(page), 'picked by hand').toBeCloseTo(opened, 1);
});

test('a watermark in Cairo is drawn in Cairo', async ({ page }) => {
    const fetched = watchCairo(page);
    await cairoComesLater(page);
    await boot(page);
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Watermark', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Custom Watermark…' }).click();
    const dialog = page.getByRole('dialog', { name: 'Watermark' });
    await dialog.getByRole('textbox', { name: 'Text' }).fill('مسودة');
    await dialog.getByLabel('Font').selectOption('Cairo');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await settle(page);
    expect(fetched()).toBe(1);
    expect(await page.evaluate(() => (window as any).__fontRegistry.isLoaded('cairo'))).toBe(true);
});
