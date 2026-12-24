import { expect, test, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { clickCell, dragCells, labels, mirrorRows, openTable, press } from './helpers/cells';
import { block, caretRectAt, inCell, openDocx, p } from './helpers/tables';

/* Issue #915 - a table row nothing of which shows is not there for the reader:
 * no height, no lines, no stop for Tab and the arrow keys, nothing for the
 * screen reader. The file keeps it. */

const off = '<w:rPr><w:vanish/></w:rPr>';
const hiddenCell = (text: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="1800" w:type="dxa"/></w:tcPr>` +
    `<w:p><w:pPr>${off}</w:pPr><w:r>${off}<w:t>${text}</w:t></w:r></w:p></w:tc>`;
const cell = (text: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="1800" w:type="dxa"/></w:tcPr>${p(text)}</w:tc>`;
const row = (cells: string[]): string => `<w:tr>${cells.join('')}</w:tr>`;

const SECRET = row([hiddenCell('SECRET one'), hiddenCell('SECRET two')]);

function tableWith(middle: string): string {
    return (
        `${p('before')}<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="1800"/><w:gridCol w:w="1800"/></w:tblGrid>` +
        `${row([cell('top a'), cell('top b')])}${middle}${row([cell('low a'), cell('low b')])}` +
        `</w:tbl>${p('after')}`
    );
}

async function open(page: Page, middle: string): Promise<void> {
    await openDocx(page, 'rows.docx', storedDocx(documentXml(tableWith(middle))));
    await settle(page);
}

const savedXml = async (page: Page): Promise<string> =>
    readZipEntry(await saveFile(page), 'word/document.xml');


test('a hidden row takes no room and no key stops in it', async ({ page }) => {
    await boot(page);
    await open(page, '');
    const plain = await caretRectAt(page, block(2));
    await open(page, SECRET);
    const behind = await caretRectAt(page, block(2));
    expect(behind.y).toBeCloseTo(plain.y, 1);
    expect(await mirrorRows(page)).toEqual([
        ['top a', 'top b'],
        ['low a', 'low b'],
    ]);

    await clickCell(page, [0, 1]);
    await press(page, 'Tab');
    await page.keyboard.type('X');
    await settle(page);
    expect((await mirrorRows(page))[1]).toEqual(['X', 'low b']);
    await press(page, 'Control+z');

    await clickCell(page, [0, 0]);
    await press(page, 'End');
    await press(page, 'ArrowDown');
    await page.keyboard.type('Y');
    await settle(page);
    expect((await mirrorRows(page))[1]).toEqual(['low aY', 'low b']);
    await press(page, 'Home');
    await press(page, 'ArrowLeft');
    await page.keyboard.type('Z');
    await settle(page);
    expect((await mirrorRows(page))[0]).toEqual(['top a', 'top bZ']);

    const xml = await savedXml(page);
    expect(xml).toContain(SECRET);
});

test('the Font dialog hides the rows that are selected, and Undo brings them back', async ({
    page,
}) => {
    await boot(page);
    await openTable(page, labels(4, 3));
    const line = async () => (await caretRectAt(page, block(2))).y;
    const [first, second] = [
        (await caretRectAt(page, inCell(block(1), 0, 0))).y,
        (await caretRectAt(page, inCell(block(1), 1, 0))).y,
    ];
    const before = await line();

    await dragCells(page, [1, 0], [2, 2]);
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const dialog = page.locator('.nge-font-dialog');
    await dialog.locator('[data-nge-field="hidden"]').check();
    await page.locator('.nge-dialog__footer button', { hasText: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    expect((await mirrorRows(page)).map((r) => r[0])).toEqual(['r0c0', 'r3c0']);
    expect(await line()).toBeCloseTo(before - 2 * (second - first), 0);
    const xml = await savedXml(page);
    expect(xml.match(/<w:tr[ >]/g)).toHaveLength(4);
    expect(xml).toContain('r2c2');

    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(labels(4, 3));
    expect(await line()).toBeCloseTo(before, 1);
});
