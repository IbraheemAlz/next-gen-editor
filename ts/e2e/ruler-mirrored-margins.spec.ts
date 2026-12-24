import { fileURLToPath } from 'node:url';
import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openFile } from './helpers/files';

/* Issue #611 - in a document with mirrored margins an even page has the inside
 * margin on its right. The ruler showed the margins of an odd page on both. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/mirror_margins.docx', import.meta.url),
);

/** 1 pt of the page in CSS px at 100 %. */
const PX = 96 / 72;

/** How wide the ruler draws the margin on the left, and how far the caret
 *  stands from the left edge of page `index` (from 0), both in points. */
async function lefts(page: Page, index: number): Promise<{ ruler: number; caret: number }> {
    await settle(page);
    const px = await page.evaluate((i) => {
        const wide = (sel: string) => document.querySelector(sel)!.getBoundingClientRect();
        const card = `.editor-page[data-page-index="${i}"]`;
        const caret = document.querySelector(`${card} .caret`)?.getBoundingClientRect();
        return {
            ruler: wide('.nge-ruler__margin--left').width,
            caret: caret === undefined ? NaN : caret.left - wide(card).left,
        };
    }, index);
    return { ruler: Math.round(px.ruler / PX), caret: Math.round(px.caret / PX) };
}

/** The ruler's margin ends where the text of page `index` begins. */
async function expectLeft(page: Page, index: number, pt: number): Promise<void> {
    await expect.poll(() => lefts(page, index)).toEqual({ ruler: pt, caret: pt });
}

/** To the start of the line below or above. */
const go = async (page: Page, key: 'ArrowDown' | 'ArrowUp') => {
    await page.keyboard.press(key);
    await page.keyboard.press('Home');
};

test('the ruler turns with the page the caret is on', async ({ page }) => {
    await boot(page);
    await openFile(page, FIXTURE);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await expectLeft(page, 0, 144);
    await go(page, 'ArrowDown');
    await expectLeft(page, 1, 36);
    await go(page, 'ArrowDown');
    await expectLeft(page, 2, 144);
    await go(page, 'ArrowUp');
    await go(page, 'ArrowUp');
    await expectLeft(page, 0, 144);

    /* On an even page too, the menu names the margins as the document does. */
    await go(page, 'ArrowDown');
    await expectLeft(page, 1, 36);
    await page.getByRole('tab', { name: 'Layout', exact: true }).click();
    await page.getByRole('button', { name: 'Margins', exact: true }).click();
    await expect(page.getByRole('menu').getByText(/Inside: 2"/).first()).toBeVisible();
});

test('it goes by the page numbers, wherever a section starts them over', async ({ page }) => {
    const margins =
        '<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="720" w:bottom="1440" w:left="2880"/>';
    const line = (text: string) => `<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`;
    const next = (text: string) =>
        `<w:p><w:r><w:br w:type="page"/></w:r><w:r><w:t>${text}</w:t></w:r></w:p>`;
    /* Numbers 2 and 3, a side left empty, then 1 and 2. */
    const body =
        line('two') +
        next('three') +
        `<w:p><w:pPr><w:sectPr>${margins}<w:pgNumType w:start="2"/></w:sectPr></w:pPr></w:p>` +
        line('one') +
        next('two again') +
        `<w:sectPr>${margins}<w:pgNumType w:start="1"/></w:sectPr>`;
    const settings =
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        '<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:mirrorMargins/></w:settings>';
    await boot(page);
    await openFile(page, {
        name: 'numbers.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(storedDocx(documentXml(body), undefined, settings)),
    });
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await expectLeft(page, 0, 36);
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('Home');
    await expect(page.locator('.editor-page')).toHaveCount(5);
    await expectLeft(page, 4, 36);
    await go(page, 'ArrowUp');
    await expectLeft(page, 3, 144);
});
