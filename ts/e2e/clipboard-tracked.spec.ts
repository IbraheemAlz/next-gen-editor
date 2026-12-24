import { test, expect, type Page } from '@playwright/test';
import { copied, copyKeys, editorPage, flavours, pasteKeys, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import { settle } from './helpers/editor';
import { downloaded } from './helpers/files';
import { reviewRows, setTracking, showMarkup } from './helpers/review';
import { openDocx } from './helpers/tables';

/* Issue #1102 — struck text is a note to the other authors, no text of the
 * document: a copy, a cut and an export leave it out. By the keys and the
 * File menu; two pages of one browser are two documents. */

test.use({ viewport: { width: 1280, height: 1400 } });

const run = (text: string): string =>
    `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const BODY =
    `<w:p>${run('The STRUCK report.')}</w:p><w:p>${run('Second line.')}</w:p>` +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';

/** The text with review mode on, its second word struck by hand. */
async function struckWord(page: Page): Promise<void> {
    await openDocx(page, 'report.docx', storedDocx(documentXml(BODY)));
    await setTracking(page, true);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Control+ArrowRight');
    await page.keyboard.press('Control+Shift+ArrowRight');
    await page.keyboard.press('Delete');
    await settle(page);
    await expect(reviewRows(page)).toHaveText(/STRUCK/);
}

const all = async (page: Page): Promise<string> => Object.values(await flavours(page)).join('\n');

test('a copy holds no struck text, and neither does what is pasted of it', async ({ context }) => {
    const a = await editorPage(context);
    await struckWord(a);
    await a.keyboard.press('Control+a');
    await settle(a);
    const clip = await copyKeys(a, 'report');
    expect(clip['text/plain']).toBe('The report.\nSecond line.');
    expect(await all(a)).not.toContain('STRUCK');

    const b = await editorPage(context);
    await pasteKeys(b);
    const pasted = await savedXml(b);
    expect(pasted).toContain('report.');
    expect(pasted).not.toMatch(/STRUCK|<w:del/);
});

test('a selection of nothing but struck text leaves the clipboard alone', async ({ context }) => {
    const page = await editorPage(context);
    await struckWord(page);
    await page.evaluate(() => navigator.clipboard.writeText('from before'));
    /* Over the struck word alone. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Control+ArrowRight');
    await page.keyboard.press('Control+Shift+ArrowRight');
    await settle(page);
    await expect(page.locator('.selection-rect').first()).toBeAttached();
    await page.keyboard.press('Control+c');
    await settle(page);
    await page.waitForTimeout(500);
    expect(await flavours(page)).toEqual({ 'text/plain': 'from before' });
});

test('a cut and its paste bring back what was there to read', async ({ context }) => {
    const page = await editorPage(context);
    await struckWord(page);
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Shift+End');
    await settle(page);
    await copyKeys(page, 'report', 'Control+x');
    expect(await all(page)).not.toContain('STRUCK');
    await settle(page);
    await pasteKeys(page);
    await showMarkup(page, 'No Markup');
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror).toContainText('The report.');
    await expect(mirror).not.toContainText('STRUCK');
    /* Original shows the document as it was, and a copy takes what it shows. */
    await showMarkup(page, 'Original');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    await settle(page);
    const was = await copied(page, () => page.keyboard.press('Control+c'));
    expect(was['text/plain']).toBe('The STRUCK report.\nSecond line.');
});

test('a web page and a text file of the document hold no struck text', async ({ context }) => {
    const page = await editorPage(context);
    await struckWord(page);
    for (const [row, file] of [
        [/^HTML/, /\.html$/],
        [/^Plain Text/, /\.txt$/],
    ] as const) {
        const { name, bytes } = await downloaded(page, async () => {
            await page.locator('.nge-fm__trigger').click();
            await page.getByRole('menuitem', { name: /^Export/ }).click();
            await page.getByRole('menuitem', { name: row }).click();
        });
        expect(name).toMatch(file);
        const text = bytes.toString('utf8');
        expect(text).toContain('report.');
        expect(text).not.toContain('STRUCK');
    }
});
