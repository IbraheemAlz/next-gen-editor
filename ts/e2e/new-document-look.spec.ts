import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { newDocument } from './helpers/files';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';

/* Issues #932 / #1016 — a new document has Word's look and says so in the
 * file: Arial 12 pt, 278/240 lines, 8 pt after a paragraph, Word's built-in
 * styles in the gallery. (`prod-build.spec.ts` proves that the program starts
 * on such a page; the test server starts on the demo line.) */

const INPUT = 'textarea[data-nge-hidden-input]';
const family = (page: Page) => page.locator('.nge-font__family');
const size = (page: Page) => page.locator('.nge-font__size');
const style = (page: Page) => page.locator('.nge-styles__trigger');

/** The top of the caret, in points down the page (at 100 % zoom). */
async function caretTop(page: Page): Promise<number> {
    await settle(page);
    const box = await page.locator('.caret').boundingBox();
    return ((box?.y ?? Number.NaN) * 72) / 96;
}

async function styles(page: Page): Promise<{ document: string; styles: string }> {
    const bytes = await saveThroughFileMenu(page);
    return { document: partXml(bytes, 'word/document.xml'), styles: partXml(bytes, 'word/styles.xml') };
}

test('File > New: an empty page in Word’s look, which the file says', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await openTab(page, 'Home');
    await expect(style(page)).toHaveText(/Normal/);
    await expect(family(page).locator('option:checked')).toHaveText('Arial');
    await expect(size(page)).toHaveValue('12');
    /* The program's own font is nowhere called replaced. */
    await expect(page.locator('.nge-font__source')).toHaveCount(0);

    await page.locator(INPUT).focus();
    await page.keyboard.type('one');
    const first = await caretTop(page);
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('line');
    const second = await caretTop(page);
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    const third = await caretTop(page);
    /* Arial's own line at 12 pt is 13.8 pt; times 278/240, and 8 pt more
       between two paragraphs. */
    expect(second - first).toBeCloseTo(15.98, 0);
    expect(third - second).toBeCloseTo(23.98, 0);

    const saved = await styles(page);
    expect(saved.styles).toContain('w:ascii="Arial"');
    expect(saved.styles, 'the Arabic of a new document').toContain('w:cs="Cairo"');
    expect(saved.styles).toMatch(/<w:docDefaults>.*<w:sz w:val="24"\/><w:szCs w:val="24"\/>/s);
    expect(saved.styles).toContain('<w:lang w:val="en-US" w:bidi="ar-SA"/>');
    expect(saved.styles).toMatch(/<w:pPrDefault>.*w:after="160".*w:line="278"/s);
    /* Nothing of it is on the paragraphs: they follow the document. */
    expect(saved.document).not.toMatch(/<w:(sz|rFonts|spacing)\b/);
});

test('a font can be taken back to the one the document came with', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.locator(INPUT).focus();
    await page.keyboard.type('text');
    const fonts = async () => {
        const { document } = await styles(page);
        expect(document).toContain('text</w:t>');
        return document.match(/<w:rFonts[^>]*>/g) ?? [];
    };
    await page.keyboard.press('Control+a');
    await openTab(page, 'Home');
    await family(page).selectOption({ label: 'Arial' });
    await family(page).selectOption('carlito');
    await settle(page);
    await expect(family(page).locator('option:checked')).toHaveText(/Carlito/);
    await family(page).selectOption('arial');
    await settle(page);
    await expect(family(page).locator('option:checked')).toHaveText('Arial');
    /* The letters follow the document again. A font of the list is chosen for
       Arabic, too, as in Word, and there the document has another one. */
    expect(new Set(await fonts())).toEqual(new Set(['<w:rFonts w:cs="Arial"/>']));
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Space');
    await settle(page);
    expect(await fonts()).toEqual([]);
});

test('a list uses Word’s list style and gives it back', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await openTab(page, 'Home');
    await page.locator(INPUT).focus();
    await page.keyboard.type('Before');
    await page.keyboard.press('Enter');
    await settle(page);
    await page.getByRole('button', { name: 'Bulleted list', exact: true }).click();
    await page.locator(INPUT).focus();
    await page.keyboard.type('one');
    const first = await caretTop(page);
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    /* No gap between two items, as in Word. */
    expect((await caretTop(page)) - first).toBeCloseTo(15.98, 0);
    await expect(style(page)).toHaveText(/List Paragraph/);
    /* Enter in an empty item ends the list. */
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await expect(style(page)).toHaveText(/Normal/);
    await page.keyboard.type('After');
    await settle(page);

    const { document, styles: part } = await styles(page);
    const names = [...document.matchAll(/<w:p(?: [^>]*)?>(.*?)<\/w:p>/gs)].map(
        ([, p = '']) => p.match(/<w:pStyle w:val="([^"]*)"/)?.[1] ?? '',
    );
    expect(names).toEqual(['', 'ListParagraph', 'ListParagraph', '']);
    expect(part).toMatch(/w:styleId="ListParagraph".*?<w:ind w:left="720"\/>.*?<w:contextualSpacing\/>/s);
});

test('the gallery offers Word’s quotes and No Spacing, and applies them', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await openTab(page, 'Home');
    await page.locator(INPUT).focus();
    await page.keyboard.type('Said the poet');
    await style(page).click();
    await page.locator('.nge-styles__item[data-nge-style="IntenseQuote"]').click();
    await expect(style(page)).toHaveText(/Intense Quote/);
    await page.locator(INPUT).focus();
    /* The next paragraph is an ordinary one again. */
    await page.keyboard.press('Enter');
    await expect(style(page)).toHaveText(/Normal/);
    await style(page).click();
    await page.locator('.nge-styles__item[data-nge-style="NoSpacing"]').click();
    await expect(style(page)).toHaveText(/No Spacing/);
    const { styles: part } = await styles(page);
    const quote = part.match(/<w:style [^>]*w:styleId="IntenseQuote".*?<\/w:style>/s)?.[0] ?? '';
    for (const said of [
        '<w:jc w:val="center"/>',
        '<w:ind w:left="864" w:right="864"/>',
        'w:before="360"',
        '<w:color w:val="0F4761"/>',
        '<w:i/>',
    ]) {
        expect(quote).toContain(said);
    }
});

test('a file that names no size has Word’s: 10 pt Times New Roman', async ({ page }) => {
    await boot(page);
    const text = documentXml('<w:p><w:r><w:t>Plain</w:t></w:r></w:p>');
    await openThroughFileMenu(page, Buffer.from(storedDocx(text, stylesXml(''))));
    await expect.poll(() => documentText(page)).toBe('Plain');
    await openTab(page, 'Home');
    await expect(size(page)).toHaveValue('10');
    await expect(family(page).locator('option:checked')).toHaveText(/Times New Roman/);
});
