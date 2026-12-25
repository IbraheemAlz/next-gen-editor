import { expect, test, type Page } from '@playwright/test';
import { readZipEntry } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { crash, snapshotted } from './helpers/event-log';
import { openFile, saveFile } from './helpers/files';
import { caretBox } from './helpers/images';
import { documentOf } from './helpers/made-font';

/* Issue #1454 - Urdu has a 4, a 6 and a 7 of its own, and a font sets them where
 * the document says that the text is Urdu (`<w:lang w:bidi="ur-PK"/>`). Those of
 * Cairo are narrower than the usual ones: 1470 units against 1766 (HarfBuzz). */

const INPUT = 'textarea[data-nge-hidden-input]';
const DIGITS = '۴۶۷';

const line = (language: string, text = DIGITS) =>
    `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rFonts w:ascii="Cairo" w:hAnsi="Cairo" w:cs="Cairo"/>` +
    `<w:szCs w:val="72"/><w:rtl/><w:lang w:bidi="${language}"/></w:rPr><w:t>${text}</w:t></w:r></w:p>`;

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

test('text marked as Urdu has the digits of Urdu', async ({ page }) => {
    await boot(page);
    const cell = `<w:tbl><w:tr><w:tc>${line('ur-PK')}</w:tc></w:tr></w:tbl><w:p/>`;
    await openFile(page, documentOf(line('fa-IR') + line('ur-PK') + cell));
    const usual = await lineWidth(page, 0);
    const urdu = await lineWidth(page, 1);
    expect(urdu / usual).toBeCloseTo(1470 / 1766, 2);
    expect(await lineWidth(page, 2), 'in a cell').toBeCloseTo(urdu, 1);

    /* Typed text goes on in the language, one step takes it back. */
    await lineWidth(page, 1);
    await page.keyboard.insertText('۴');
    const longer = await lineWidth(page, 1);
    expect(longer / usual, 'one more 4 of Urdu').toBeCloseTo((1470 + 561) / 1766, 2);
    expect(await documentText(page)).toContain(`${DIGITS}۴`);
    await page.keyboard.press('ControlOrMeta+z');
    expect(await lineWidth(page, 1)).toBeCloseTo(urdu, 1);
    await page.keyboard.press('ControlOrMeta+y');

    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(xml.match(/w:bidi="ur-PK"/g)).toHaveLength(2);
    expect(xml).toContain(`${DIGITS}۴`);
    await snapshotted(page);
    await crash(page);
    await expect.poll(() => lineWidth(page, 1), 'after a crash').toBeCloseTo(longer, 1);
});
