import { expect, test, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { saveFile } from './helpers/files';
import { clickCell, dragCells, labels, mirrorRows, openTable, press } from './helpers/cells';
import { expectBackInText, modal, okOf } from './helpers/dialogs';

/* Issue #1355 - "Split Cells" with its dialog, from the Table tab and from the
 * page's menu: any cell, selected cells joined first or each for itself, a cell
 * that is merged already. */

test.beforeEach(({ page }) => boot(page));

const columns = (page: Page) => modal(page).getByLabel('Number of columns');
const rows = (page: Page) => modal(page).getByLabel('Number of rows');
const joined = (page: Page) => modal(page).getByRole('checkbox', { name: 'Merge cells before split' });

/** The dialog, by the button of the Table tab. */
async function open(page: Page): Promise<void> {
    await openTab(page, 'Table');
    await page.getByRole('button', { name: 'Split cells', exact: true }).click();
    await expect(modal(page)).toBeVisible();
}

test('any cell is split into columns and rows; its neighbours and its text stay', async ({ page }) => {
    await openTable(page, labels(3, 3));
    await clickCell(page, [1, 1]);
    await open(page);
    await expect(columns(page)).toBeFocused();
    await expect(columns(page)).toHaveValue('2');
    await expect(rows(page)).toHaveValue('1');
    await expect(joined(page)).toBeDisabled();
    await rows(page).fill('2');
    await page.keyboard.press('Enter');
    await expectBackInText(page);
    expect(await mirrorRows(page)).toEqual([
        ['r0c0', 'r0c1', 'r0c2'],
        ['r1c0', 'r1c1', '', 'r1c2'],
        ['', ''],
        ['r2c0', 'r2c1', 'r2c2'],
    ]);
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(xml.match(/<w:gridCol /g)).toHaveLength(4);
    expect(xml.match(/<w:gridSpan w:val="2"\/>/g), 'above and below').toHaveLength(2);
    expect(xml.match(/<w:vMerge w:val="restart"\/>/g), 'left and right').toHaveLength(2);
    /* The caret stood behind the first letter. */
    await page.keyboard.type('X');
    expect((await mirrorRows(page))[1]).toEqual(['r1c0', 'rX1c1', '', 'r1c2']);
    await press(page, 'Control+z');
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(labels(3, 3));
});

test('selected cells: joined first, or each for itself', async ({ page }) => {
    await openTable(page, labels(2, 2));
    await dragCells(page, [0, 0], [1, 0]);
    await open(page);
    await expect(joined(page)).toBeChecked();
    await expect(columns(page)).toHaveValue('2');
    await expect(rows(page)).toHaveValue('2');
    await joined(page).uncheck();
    await expect(rows(page)).toHaveValue('1');
    await okOf(page).click();
    await expectBackInText(page);
    expect(await mirrorRows(page)).toEqual([
        ['r0c0', '', 'r0c1'],
        ['r1c0', '', 'r1c1'],
    ]);
    await press(page, 'Control+z');
    await dragCells(page, [0, 0], [1, 0]);
    await open(page);
    await okOf(page).click();
    await expectBackInText(page);
    expect(await mirrorRows(page)).toEqual([
        ['r0c0|r1c0', '', 'r0c1'],
        ['', '', 'r1c1'],
    ]);
});

test('a cell over three rows is split into one or three; the menu of the page has it too', async ({
    page,
}) => {
    await openTable(page, labels(3, 2));
    await dragCells(page, [0, 0], [2, 0]);
    await openTab(page, 'Table');
    await page.getByRole('button', { name: 'Merge cells', exact: true }).click();
    await settle(page);
    const caret = (await page.locator('.caret').boundingBox())!;
    await page.mouse.click(caret.x + 2, caret.y + caret.height / 2, { button: 'right' });
    await page.getByRole('menuitem', { name: 'Split Cells…' }).click();
    await expect(columns(page)).toHaveValue('1');
    await expect(rows(page)).toHaveValue('3');
    await rows(page).fill('2');
    await okOf(page).click();
    await expect(modal(page).getByRole('alert')).toHaveText(
        'Possible numbers of rows for this cell: 1 and 3.',
    );
    await rows(page).fill('3');
    await columns(page).fill('2');
    await okOf(page).click();
    await expectBackInText(page);
    expect(await mirrorRows(page)).toEqual([
        ['r0c0|r1c0|r2c0', '', 'r0c1'],
        ['', '', 'r1c1'],
        ['', '', 'r2c1'],
    ]);
});
