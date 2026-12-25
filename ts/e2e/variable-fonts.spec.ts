import { expect, test, type Page } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { crash, snapshotted } from './helpers/event-log';
import { openFile, pdfFonts, saveFile } from './helpers/files';
import { caretBox } from './helpers/images';
import { documentOf } from './helpers/made-font';

/* Issue #1329 - Cairo is one file with all its weights and its slant (a
 * variable font): bold and italic text is set in letters of that weight, which
 * have widths of their own, on the page and in a PDF. A thickened letter keeps
 * the width it had. */

const INPUT = 'textarea[data-nge-hidden-input]';
const fontList = (page: Page) => page.getByRole('combobox', { name: 'Font family' });

/** How wide the line is, from the one end of the caret to the other. */
async function lineWidth(page: Page): Promise<number> {
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return Math.abs((await caretBox(page))!.x - from);
}

for (const [script, text, wider] of [
    ['Latin', 'Hamburg Hamburg', 1.02],
    ['Arabic', 'السلام عليكم', 1.08],
] as const) {
    test(`${script} text in Cairo is bold and italic with the letters of the font`, async ({
        page,
    }) => {
        await boot(page);
        await openTab(page, 'Home');
        await page.locator(INPUT).focus();
        await page.keyboard.press('ControlOrMeta+a');
        await page.keyboard.press('Delete');
        await fontList(page).selectOption('cairo');
        const size = page.getByRole('spinbutton', { name: 'Font size (pt)' });
        await size.fill('36');
        await size.press('Enter');
        await page.locator(INPUT).focus();
        await page.keyboard.insertText(text);
        const plain = await lineWidth(page);

        await page.keyboard.press('ControlOrMeta+a');
        await page.keyboard.press('ControlOrMeta+b');
        const bold = await lineWidth(page);
        expect(bold / plain, 'the bold letters are wider').toBeGreaterThan(wider);
        await expect(fontList(page)).toHaveValue('cairo');

        await page.keyboard.press('ControlOrMeta+a');
        await page.keyboard.press('ControlOrMeta+i');
        const both = await lineWidth(page);
        expect(Math.abs(both / plain - 1), 'and stay so when slanted').toBeGreaterThan(wider - 1);
        expect(await pdfFonts(page)).toContain('cairo:bold-italic');

        await page.locator(INPUT).focus();
        await page.keyboard.press('ControlOrMeta+z');
        expect(await lineWidth(page), 'one step back').toBeCloseTo(bold, 1);
        await page.keyboard.press('ControlOrMeta+z');
        expect(await lineWidth(page), 'and one more').toBeCloseTo(plain, 1);
        await page.keyboard.press('ControlOrMeta+y');
        expect(await lineWidth(page)).toBeCloseTo(bold, 1);
        expect(await documentText(page)).toBe(text);

        await snapshotted(page);
        await crash(page);
        expect(await lineWidth(page), 'after a crash').toBeCloseTo(bold, 1);
    });
}

test('a document with bold Cairo in a cell is measured and saved in it', async ({ page }) => {
    await boot(page);
    const run = (looks: string) =>
        `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Cairo" w:hAnsi="Cairo" w:cs="Cairo"/>` +
        `${looks}<w:szCs w:val="56"/><w:rtl/></w:rPr><w:t>السلام عليكم</w:t></w:r></w:p>`;
    const table = `<w:tbl><w:tr><w:tc>${run('<w:bCs/>')}</w:tc></w:tr></w:tbl>`;
    await openFile(page, documentOf(run('') + run('<w:bCs/>') + table + '<w:p/>'));
    await page.keyboard.press('ControlOrMeta+Home');
    const plain = await lineWidth(page);
    await page.keyboard.press('ArrowDown');
    const bold = await lineWidth(page);
    expect(bold / plain, 'wider').toBeGreaterThan(1.08);
    await page.keyboard.press('ArrowDown');
    expect(await lineWidth(page), 'in a cell').toBeCloseTo(bold, 1);
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(xml.match(/<w:bCs\/>/g)).toHaveLength(2);
});
