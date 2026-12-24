import { expect, test, type Page } from '@playwright/test';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, ribbonTool, settle } from './helpers/editor';
import { downloaded } from './helpers/files';
import { pdfPagePieces } from './helpers/pdf-text';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #1014 - an old form field keeps its look: Bold given to a check box
 * is in the saved file and shows after the file is opened again, and a PDF has
 * the box and a list's entry of two scripts as text.
 *
 * Every step is a real click, key or button; `__dispatch` only measures where
 * a character is. */

const field = (name: string, keyword: string, data: string): string =>
    `<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="${name}"/><w:enabled/>` +
    `<w:calcOnExit w:val="0"/>${data}</w:ffData></w:fldChar></w:r>` +
    `<w:r><w:instrText xml:space="preserve"> ${keyword} </w:instrText></w:r>` +
    '<w:r><w:fldChar w:fldCharType="end"/></w:r>';
const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;

const BOX = field(
    'Agree',
    'FORMCHECKBOX',
    '<w:checkBox><w:sizeAuto/><w:default w:val="0"/></w:checkBox>',
);
const CITY = field(
    'City',
    'FORMDROPDOWN',
    '<w:ddList><w:listEntry w:val="الرياض Riyadh"/><w:listEntry w:val="جدة"/></w:ddList>',
);
const DOCUMENT = storedDocx(
    documentXml(
        `<w:p>${run('Agree: ')}${BOX}${run(' yes')}</w:p>` +
            `<w:p>${run('City: ')}${CITY}</w:p><w:p>${run('The end.')}</w:p>`,
    ),
);

async function selectBox(page: Page): Promise<void> {
    const from = await caretRectAt(page, block(0), 'Agree: '.length);
    const p = await client(page, from.x, from.y + from.h / 2);
    await caretRectAt(page, block(2), 0);
    await page.mouse.click(p.x, p.y);
    await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
}

const pressed = async (page: Page): Promise<string | null> =>
    (await ribbonTool(page, 'Home', 'Bold')).getAttribute('aria-pressed');

test.beforeEach(async ({ page }) => {
    await boot(page);
    await openDocx(page, 'form.docx', DOCUMENT);
    await expect(page.locator('.a11y-mirror p').first()).toHaveText('Agree: ☐ yes');
});

test('Bold given to a check box is in the file and is there again', async ({ page }) => {
    await selectBox(page);
    expect(await pressed(page)).toBe('false');
    await page.keyboard.press('Control+b');
    await expect.poll(() => pressed(page)).toBe('true');

    const saved = await saveThroughFileMenu(page);
    const xml = partXml(saved, 'word/document.xml');
    const runs = xml.slice(xml.indexOf('<w:t xml:space="preserve">Agree: '), xml.indexOf(' yes</w:t>'));
    /* Its three runs, and nothing beside it. */
    expect(runs.match(/<w:r><w:rPr><w:b\/><w:bCs\/><\/w:rPr>/g)).toHaveLength(3);
    expect(xml.match(/<w:b\/>/g)).toHaveLength(3);
    expect(xml).toContain('<w:name w:val="Agree"/>');

    await openThroughFileMenu(page, saved);
    await selectBox(page);
    await expect.poll(() => pressed(page)).toBe('true');
});

test('a PDF has the box and the entry of two scripts as text', async ({ page }) => {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Export/ }).click();
    await page.getByRole('menuitem', { name: /^PDF…/ }).click();
    const { bytes } = await downloaded(page, () =>
        page.getByRole('menuitem', { name: /PDF\/A-1b/ }).click(),
    );
    const text = pdfPagePieces(bytes).flat().join('');
    expect(text).toContain('Agree: ☐ yes');
    expect(text).toContain('الرياض');
    expect(text).toContain('Riyadh');
});
