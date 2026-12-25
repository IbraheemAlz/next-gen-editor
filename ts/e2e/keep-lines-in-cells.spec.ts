import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { openDocx, p, tbl } from './helpers/tables';

/* Issue #1450 - "Keep lines together" on a paragraph in a table cell: where a
 * page cuts its row, the paragraph goes on whole and takes the row along, as on
 * Word's page (25 December 2026). It was cut like any other.
 *
 * Real keys and the Paragraph dialog; the page the caret stands on says where a
 * line is. */

test.use({ viewport: { width: 1280, height: 1000 } });

/** Lines of text above the table: nine of 72 pt fill a page, so three lines of
 * the row have room. */
const ABOVE = 6;
const LETTER =
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

/** A row of two cells, six lines in each. */
function sixLines(rtl: boolean): Uint8Array {
    const look = `${rtl ? '<w:bidi/>' : ''}<w:spacing w:before="0" w:after="0" w:line="1440" w:lineRule="exact"/>`;
    const text = (words: string): string =>
        rtl ? p(words, look).replace('<w:r>', '<w:r><w:rPr><w:rtl/></w:rPr>') : p(words, look);
    const word = rtl ? 'سطر' : 'line';
    const above = Array.from({ length: ABOVE }, (_, i) => text(`${word} ${i}`)).join('');
    const cell = text(Array(6).fill(word).join('</w:t><w:br/><w:t>'));
    const table = tbl([3000, 3000], [[cell, cell]]);
    const placed = rtl ? table.replace('<w:tbl>', '<w:tbl><w:tblPr><w:bidiVisual/></w:tblPr>') : table;
    return storedDocx(documentXml(`${above}${placed}${text(word)}${LETTER}`));
}

async function keys(page: Page, ...pressed: string[]): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (const key of pressed) await page.keyboard.press(key);
    await settle(page);
}

/** The caret into the first line of the first cell. */
const toTheRow = (page: Page): Promise<void> =>
    keys(page, 'Control+Home', ...Array<string>(ABOVE).fill('ArrowDown'));

/** The page the caret stands on. */
async function caretPage(page: Page): Promise<number> {
    await settle(page);
    return page.evaluate(() => {
        const card = document.querySelector('.editor-page .caret')?.closest<HTMLElement>('.editor-page');
        return Number(card?.dataset.pageIndex ?? -1);
    });
}

async function save(page: Page): Promise<{ file: Uint8Array; xml: string }> {
    const file = new Uint8Array(await saveFile(page));
    return { file, xml: readZipEntry(file, 'word/document.xml') };
}

for (const rtl of [false, true]) {
    test(`a paragraph kept together in a cell takes its row to the next page, ${
        rtl ? 'right to left' : 'left to right'
    } (#1450)`, async ({ page }) => {
        await boot(page);
        await openDocx(page, 'kept.docx', sixLines(rtl));
        const before = (await save(page)).xml;
        await toTheRow(page);
        expect(await caretPage(page), 'the row begins on the first page').toBe(0);
        await keys(page, 'ArrowDown', 'ArrowDown', 'ArrowDown');
        expect(await caretPage(page), 'its fourth line is on the second').toBe(1);
        await toTheRow(page);

        await (await ribbonTool(page, 'Home', 'Paragraph options…')).click();
        const dialog = page.getByRole('dialog', { name: 'Paragraph', exact: true });
        await dialog.getByLabel('Keep lines together', { exact: true }).check();
        await dialog.getByRole('button', { name: 'OK' }).click();
        await expect(dialog).toHaveCount(0);
        expect(await caretPage(page), 'the paragraph goes on whole').toBe(1);
        /* So does the cell beside it: Tab selects its text, the arrow goes to
         * where that begins. */
        await keys(page, 'Tab', rtl ? 'ArrowRight' : 'ArrowLeft');
        expect(await caretPage(page), 'and the row with it').toBe(1);

        await keys(page, 'Control+z');
        await toTheRow(page);
        expect(await caretPage(page), 'one step back').toBe(0);
        expect((await save(page)).xml).toBe(before);

        await keys(page, 'Control+y');
        await toTheRow(page);
        expect(await caretPage(page)).toBe(1);
        const { file, xml } = await save(page);
        expect(xml.replace('<w:keepLines/>', ''), 'nothing else changed').toBe(before);
        expect(xml).not.toBe(before);
        await openDocx(page, 'again.docx', file);
        await toTheRow(page);
        expect(await caretPage(page), 'after save and open').toBe(1);
    });
}
