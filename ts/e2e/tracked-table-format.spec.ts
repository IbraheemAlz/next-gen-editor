import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { decide, decideAll, reviewRows, setTracking, showMarkup } from './helpers/review';
import { openDocx, openTableMenu, p, tbl } from './helpers/tables';

/* Issue #660 - with Track changes on, a table, a row and a cell that are set
 * another way are a change like any other: the review pane lists it, the bar
 * at the margin shows it, Reject all gives back the file that was opened and
 * Accept all what the dialog makes without review mode. Issue #488 - what no
 * record can say (columns, merged and split cells) is closed and says why.
 * Real clicks and keys; the evidence is the file File -> Save writes. */

const INPUT = 'textarea[data-nge-hidden-input]';
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>';
const FRUIT = tbl(
    [3000, 3000],
    [
        [p('Apple'), p('red')],
        [p('Kiwi'), p('green')],
    ],
);
const records = /<w:(tbl|tr|tc)PrChange /g;

const saved = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');

/** Boot on `table` between two paragraphs, the caret in its first cell. */
async function open(page: Page, table: string): Promise<void> {
    await boot(page);
    const body = p('Fruit:') + table + p('That is all.') + SECTION;
    await openDocx(page, 'table.docx', storedDocx(documentXml(body)));
    await firstCell(page);
}

async function firstCell(page: Page): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await settle(page);
    await openTab(page, 'Table');
}

/** The Table Properties dialog: the table centred, its first row 40 pt high,
 *  its first cell's text at the bottom. */
async function setTheTable(page: Page): Promise<void> {
    await firstCell(page);
    await page.getByRole('button', { name: 'Table layout', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Table Properties…', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Table Properties' });
    await dialog.getByLabel('Table alignment').selectOption('Center');
    await dialog.getByLabel('Row height is').selectOption('EXACTLY');
    await dialog.getByRole('textbox', { name: 'Row height' }).fill('40');
    await dialog.getByLabel('Vertical alignment').selectOption('Bottom');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);
}

test('a table set another way is one change: listed, rejected, accepted', async ({ page }) => {
    await open(page, FRUIT);
    const before = await saved(page);
    await setTracking(page, true);
    await setTheTable(page);
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Table formatted');
    const marked = await saved(page);
    expect(marked.match(records)).toEqual([
        '<w:tblPrChange ',
        '<w:trPrChange ',
        '<w:tcPrChange ',
    ]);
    await showMarkup(page, 'Simple Markup');
    await expect(page.locator('.nge-change-bar')).toHaveCount(1);
    await showMarkup(page, 'All Markup');
    await decideAll(page, 'Reject');
    expect(await saved(page)).toBe(before);

    await setTheTable(page);
    await expect(reviewRows(page)).toHaveCount(1);
    await decideAll(page, 'Accept');
    const accepted = await saved(page);
    expect(accepted).not.toMatch(/PrChange/);
    expect(accepted).toContain('<w:jc w:val="center"/>');
    expect(accepted.match(/<w:trHeight [^>]*w:val="800"[^>]*>/g)).toHaveLength(1);
    expect(accepted.match(/<w:vAlign w:val="bottom"\/>/g)).toHaveLength(1);
});

test("a reviewer's record in a file is decided with its card", async ({ page }) => {
    const ann = 'w:id="7" w:author="Ann" w:date="2026-03-01T00:00:00Z"';
    const now = '<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>';
    const was = '<w:shd w:val="clear" w:color="auto" w:fill="DDEBF7"/>';
    const cell = (props: string) => `<w:tcPr>${props}</w:tcPr>`;
    const record = `<w:tcPrChange ${ann}>${cell(was)}</w:tcPrChange>`;
    const first: [string, string] = [now + record, p('Apple')];
    await open(page, tbl([3000, 3000], [[first, p('red')], [p('Kiwi'), p('green')]]));
    const opened = await saved(page);
    expect(opened).toContain(cell(now + record));
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Ann');
    await decide(reviewRows(page), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await saved(page)).toBe(opened.replace(cell(now + record), cell(was)));
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await expect(reviewRows(page)).toHaveCount(1);
    await decide(reviewRows(page), 'Accept');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await saved(page)).toBe(opened.replace(record, ''));
});

test('columns, merged and split cells are closed while Track changes is on', async ({ page }) => {
    await open(page, FRUIT);
    const shapes = ['Insert column left', 'Insert column right', 'Merge cells'];
    const button = (name: string) => page.getByRole('button', { name, exact: true });
    await expect(button('Insert column left')).toBeEnabled();
    await setTracking(page, true);
    await firstCell(page);
    await page.keyboard.press('Shift+ArrowDown');
    await settle(page);
    for (const name of [...shapes, 'Split cells']) {
        await expect(button(name)).toBeDisabled();
        await expect(button(name)).toHaveAttribute('title', /cannot be tracked/);
    }
    await expect(button('Insert row above')).toBeEnabled();
    await openTableMenu(page);
    const menu = page.getByRole('menu', { name: 'Page menu' });
    for (const name of [...shapes, 'Split Cells…', 'Delete column']) {
        const item = menu.getByRole('menuitem', { name, exact: true });
        await expect(item).toBeDisabled();
        await expect(item).toHaveAttribute('title', /cannot be tracked/);
    }
    await expect(menu.getByRole('menuitem', { name: 'Insert row below' })).toBeEnabled();
    await page.keyboard.press('Escape');
    await setTracking(page, false);
    await openTab(page, 'Table');
    await expect(button('Merge cells')).toBeEnabled();
});
