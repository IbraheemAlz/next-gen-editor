import { expect, test, type Page } from '@playwright/test';
import { cairoComesLater, forText } from './helpers/cairo';
import { readZipEntry } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { crash, snapshotted } from './helpers/event-log';
import { openFile, pdfFonts, saveFile } from './helpers/files';
import { caretBox } from './helpers/images';
import { documentOf } from './helpers/made-font';

/* Issue #1479 - "Cairo SemiBold", "Cairo Light": where the static files of Cairo
 * are installed, Word lists each weight as a font of its own, and the documents
 * of Arabic offices name them. The editor has them in the one file of Cairo,
 * which it fetches for such a name too. */

const INPUT = 'textarea[data-nge-hidden-input]';
const replaced = (page: Page) => page.locator('[data-kind="replaced-fonts"]');
const shown = (page: Page) =>
    page
        .getByRole('combobox', { name: 'Font family' })
        .evaluate((box: HTMLSelectElement) => box.selectedOptions[0]?.textContent ?? '');

const line = (font: string, text = 'السلام عليكم') =>
    `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="${font}" w:hAnsi="${font}" ` +
    `w:cs="${font}"/><w:szCs w:val="56"/><w:rtl/></w:rPr><w:t>${text}</w:t></w:r></w:p>`;

/** How wide the `nth` line is, from the one end of the caret to the other. */
async function lineWidth(page: Page, nth: number): Promise<number> {
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    for (let i = 0; i < nth; i += 1) await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return Math.abs((await caretBox(page))!.x - from);
}

test('a document that names weights of Cairo is drawn in them', async ({ page }) => {
    const asked: string[] = [];
    page.on('request', (request) => {
        if (forText(request) && request.url().includes('Cairo')) asked.push(request.url());
    });
    await cairoComesLater(page);
    await boot(page);
    expect(asked, 'not before a document names it').toEqual([]);
    const cell = `<w:tbl><w:tr><w:tc>${line('Cairo SemiBold')}</w:tc></w:tr></w:tbl><w:p/>`;
    await openFile(page, documentOf(line('Cairo SemiBold') + line('Cairo Light') + cell));
    await expect.poll(() => asked.length).toBe(1);
    const [semi, light, inCell] = [
        await lineWidth(page, 0),
        await lineWidth(page, 1),
        await lineWidth(page, 2),
    ];
    /* HarfBuzz: 5567 units at weight 600, 5104 at 300. */
    expect(semi / light, 'heavier letters are wider').toBeCloseTo(5567 / 5104, 2);
    expect(inCell, 'in a cell').toBeCloseTo(semi, 1);
    await expect(replaced(page), 'nothing is replaced').toHaveCount(0);
    expect(await shown(page)).toContain('Cairo SemiBold');
    const fonts = await pdfFonts(page);
    expect(fonts).toContain('cairo:600');
    expect(fonts).toContain('cairo:300');

    /* Typing goes on in it, and the file keeps the names. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.press('End');
    await page.keyboard.insertText(' ورحمة الله');
    const longer = await lineWidth(page, 0);
    expect(longer).toBeGreaterThan(semi * 1.5);
    expect(await documentText(page)).toContain('السلام عليكم ورحمة الله');
    const saved = await saveFile(page);
    const xml = readZipEntry(saved, 'word/document.xml');
    expect(xml.match(/w:cs="Cairo SemiBold"/g)).toHaveLength(2);
    expect(xml.match(/w:cs="Cairo Light"/g)).toHaveLength(1);

    await page.keyboard.press('ControlOrMeta+z');
    expect(await lineWidth(page, 0), 'one step back').toBeCloseTo(semi, 1);
    await page.keyboard.press('ControlOrMeta+y');
    await snapshotted(page);
    await crash(page);
    await expect.poll(() => lineWidth(page, 0), 'after a crash').toBeCloseTo(longer, 1);
});

test('a font that only sounds like one of them is still named', async ({ page }) => {
    await boot(page);
    await openFile(page, documentOf(line('Cairo Play') + line('Cairo Medium')));
    await expect(replaced(page)).toContainText('Cairo Play');
    await expect(replaced(page)).not.toContainText('Cairo Medium');
});
