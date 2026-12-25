import { expect, test } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { boot, documentText } from './helpers/editor';
import { openThroughFileMenu } from './helpers/review';

/* Issue #766 - a symbol font named by a style: the page draws the bullet and
 * the Greek letters, so the screen reader's copy of the page and Ctrl+C say
 * them too, not the codes the file stores. */

const run = (text: string, look = ''): string =>
    `<w:r>${look && `<w:rPr>${look}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
const SYMBOL = '<w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr>';
const STYLES =
    `<w:style w:type="paragraph" w:styleId="Signs"><w:name w:val="Signs"/>${SYMBOL}</w:style>` +
    `<w:style w:type="character" w:styleId="Sign"><w:name w:val="Sign"/>${SYMBOL}</w:style>`;
const BODY =
    `<w:p><w:pPr><w:pStyle w:val="Signs"/></w:pPr>${run('\uF0B7 abg')}</w:p>` +
    `<w:p>${run('the letter ')}${run('p', '<w:rStyle w:val="Sign"/>')}</w:p>` +
    `<w:p><w:pPr><w:bidi/></w:pPr>${run('الزاوية ')}${run('q', '<w:rStyle w:val="Sign"/>')}</w:p>`;
const READS = ['• αβγ', 'the letter π', 'الزاوية θ'];

test('text in the symbol font of a style is read and copied as it looks', async ({ page }) => {
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    await openThroughFileMenu(page, storedDocx(documentXml(BODY), stylesXml(STYLES)));
    await expect.poll(() => documentText(page)).toBe(READS.join('\n'));
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    const copy = await copied(page, () => page.keyboard.press('ControlOrMeta+c'));
    expect(String(copy['text/plain']).replaceAll('\r\n', '\n').trimEnd()).toBe(READS.join('\n'));
});
