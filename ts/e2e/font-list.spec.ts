import { expect, test, type Page } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { boot, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import { documentOf } from './helpers/made-font';

/* Issue #474 - the font list has the names people know from Word. The editor
 * draws those fonts with others of the same widths and says with which. */

const INPUT = 'textarea[data-nge-hidden-input]';
const fontList = (page: Page) => page.getByRole('combobox', { name: 'Font family' });
const chosen = (page: Page) => fontList(page).locator('option:checked');
const sign = (page: Page) => page.locator('.nge-font__source');
const laidOutWith = (font: string, face: string) =>
    `${font} is not installed; the document is laid out with ${face}`;
const documentPart = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');

async function empty(page: Page): Promise<void> {
    await boot(page);
    await newDocument(page);
    await openTab(page, 'Home');
    await page.locator(INPUT).focus();
}

test('a font of Word stands in the list by its name, and the file has that name', async ({
    page,
}) => {
    await empty(page);
    const names = (await fontList(page).locator(':scope > option').allTextContents())
        .slice(0, -1)
        .map((name) => name.replace(/ ·$/, ''));
    expect(names).toEqual([...names].sort((a, b) => a.localeCompare(b, 'en')));
    for (const name of [
        'Arial',
        'Calibri',
        'Cambria',
        'Courier New',
        'Georgia',
        'Segoe UI',
        'Times New Roman',
    ]) {
        expect(names).toContain(name);
    }

    /* On an empty page, for the letters to come. */
    await fontList(page).selectOption({ label: 'Times New Roman' });
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('In Times');
    await expect(chosen(page)).toHaveText('Times New Roman');
    await expect(sign(page)).toHaveAttribute(
        'title',
        laidOutWith('Times New Roman', 'Liberation Serif'),
    );

    /* The next line is in it too; its Arabic letters are another font's. */
    await page.keyboard.press('Enter');
    await page.keyboard.insertText('السلام عليكم');
    await expect(chosen(page)).toHaveText('Times New Roman');
    await expect(sign(page)).toHaveAttribute(
        'title',
        laidOutWith('Times New Roman', 'Noto Naskh Arabic'),
    );

    const saved = await saveFile(page);
    const runs = readZipEntry(saved, 'word/document.xml').match(/<w:r>.*?<\/w:r>/gs) ?? [];
    expect(runs).toHaveLength(2);
    for (const run of runs) {
        for (const slot of ['ascii', 'hAnsi', 'cs']) {
            expect(run).toContain(`w:${slot}="Times New Roman"`);
        }
    }
    await openFile(page, { name: 'times.docx', mimeType: 'application/zip', buffer: saved });
    await page.locator(INPUT).focus();
    await expect(chosen(page)).toHaveText('Times New Roman');
});

test('typing a name goes to it, and a name that is not there changes nothing', async ({ page }) => {
    await empty(page);
    await page.keyboard.type('text');
    await page.keyboard.press('ControlOrMeta+a');
    await fontList(page).focus();
    await page.keyboard.type('Geo', { delay: 30 });
    await expect(chosen(page)).toHaveText('Georgia');
    await page.keyboard.press('Enter');
    await expect(page.locator(INPUT)).toBeFocused();
    await settle(page);
    await expect(sign(page)).toHaveAttribute('title', laidOutWith('Georgia', 'Gelasio'));

    await fontList(page).focus();
    await page.keyboard.type('Zapf', { delay: 30 });
    await page.keyboard.press('Enter');
    await settle(page);
    await expect(chosen(page)).toHaveText('Georgia');
    expect(await documentText(page)).toBe('text');
});

test('Arabic and Latin words in two fonts get one, in one step', async ({ page }) => {
    await boot(page);
    const run = (font: string, text: string, rtl = '') =>
        `<w:r><w:rPr><w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:cs="${font}"/>${rtl}</w:rPr>` +
        `<w:t xml:space="preserve">${text}</w:t></w:r>`;
    const line = `<w:p><w:pPr><w:bidi/></w:pPr>${run('Amiri', 'سلام ', '<w:rtl/>')}${run('Cairo', 'world')}</w:p>`;
    await openFile(page, documentOf(line));
    await openTab(page, 'Home');
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    await fontList(page).selectOption({ label: 'Calibri' });
    await settle(page);
    await expect(chosen(page)).toHaveText('Calibri');
    const words = (await documentPart(page)).match(/<w:r>.*?<\/w:r>/gs) ?? [];
    expect(words).toHaveLength(2);
    for (const word of words) expect(word).toContain('w:cs="Calibri"');

    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    const xml = await documentPart(page);
    expect(xml).toContain('w:cs="Amiri"');
    expect(xml).toContain('w:ascii="Cairo"');
    expect(xml).not.toContain('Calibri');
});

test('the Font dialog says what draws a font, as the box in the ribbon does', async ({ page }) => {
    await empty(page);
    await fontList(page).selectOption({ label: 'Courier New' });
    await page.keyboard.type('mono');
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const said = page.locator('.nge-font-dialog__source');
    await expect(said).toHaveText(['(Liberation Mono)', '(Noto Naskh Arabic)']);
    /* Not beside another font. */
    const latin = page.locator('.nge-font-dialog [data-nge-font-slot="Latin"][data-nge-field="family"]');
    await expect(latin.locator('option:checked')).toHaveText('Courier New');
    await latin.selectOption({ label: 'Cairo' });
    await expect(said).toHaveText(['(Noto Naskh Arabic)']);
});
