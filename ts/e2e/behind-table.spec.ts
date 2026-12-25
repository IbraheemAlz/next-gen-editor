import { expect, test, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { caret, keys, open, spoken, type, xmlOf } from './helpers/arabic';
import { documentXml, storedDocx } from './helpers/docx';

/* Issue #1452 - a file of another program that ends with a table: Word shows an empty
 * line below it, to click into and to type in. A save that changed nothing is the file
 * as it was. */

const cell = (text: string, more = ''): string =>
    `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>${text}</w:t></w:r></w:p>${more}</w:tc>`;
const table = (cells: string): string =>
    `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr>${cells}</w:tr></w:tbl>`;
const XML = documentXml(`${table(cell('left') + cell('right'))}<w:sectPr/>`);

/** Text that is saved behind the table. */
const line = (text: string): string =>
    XML.replace('</w:tbl>', `</w:tbl><w:p><w:r><w:t xml:space="preserve">${text}</w:t></w:r></w:p>`);

async function opened(page: Page, xml: string): Promise<void> {
    await boot(page);
    await open(page, storedDocx(xml));
    await settle(page);
}

test('below a table at the end of the file one clicks and types', async ({ page }) => {
    await opened(page, XML);
    expect(await xmlOf(page), 'nothing was changed').toBe(XML);
    expect((await spoken(page)).map((p) => p.slice(5))).toEqual(['left', 'right', '']);

    /* Two inches below the row, on the empty page. */
    const sheet = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(sheet.x + sheet.width / 2, sheet.y + 300);
    const below = (await caret(page))!;
    await keys(page, 'ArrowUp');
    expect((await caret(page))!.y, 'the click was below the table').toBeLessThan(below.y - 5);
    await keys(page, 'ArrowDown');
    expect((await caret(page))!.y, 'Down leads out of the table').toBe(below.y);

    await type(page, 'behind');
    expect(await xmlOf(page)).toBe(line('behind'));
    await keys(page, 'Control+z');
    expect(await xmlOf(page), 'undone').toBe(XML);
    await keys(page, 'Control+y', 'Control+End');
    await type(page, '!');
    expect(await xmlOf(page)).toBe(line('behind!'));
});

test('a cell that ends with a table: a letter elsewhere leaves it as it was', async ({ page }) => {
    const inner = table(cell('in') + cell('side'));
    const xml = documentXml(`${table(cell('left', inner) + cell('right'))}<w:sectPr/>`);
    await opened(page, xml);
    expect((await spoken(page)).map((p) => p.slice(5))).toEqual(['left', 'in', 'side', '', 'right', '']);
    expect(await xmlOf(page)).toBe(xml);
    await keys(page, 'Control+Home');
    await type(page, 'x');
    const saved = await xmlOf(page);
    expect(saved).toContain('</w:tbl></w:tc>');
    expect(saved).toContain('</w:tbl><w:sectPr/>');
    /* Down through the inner table and to the line below it. */
    await keys(page, 'ArrowDown', 'ArrowDown');
    await type(page, 'y');
    const typed = '</w:tbl><w:p><w:r><w:t xml:space="preserve">y</w:t></w:r></w:p></w:tc>';
    expect(await xmlOf(page)).toContain(typed);
});
