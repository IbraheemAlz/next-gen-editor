import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { clickCell, dragCells, INPUT, labels, press, tableMenu } from './helpers/cells';
import { savedXml } from './helpers/clipboard';
import { block, caretRectAt, inCell, openDocx, p, tbl } from './helpers/tables';

/* Issue #919 - the margins of a table's cells, the table's default and some
 * cells' own, set in Table Properties by real clicks and keys. Evidence: where
 * the caret stands in the cell, what the dialog shows again, the saved file. */

test.use({ viewport: { width: 1280, height: 1100 } });

const TABLE = block(1);

/** A table of 3 x 3 cells, `props` in its `<w:tblPr>`. It says how wide it is:
 *  one that does not follows its margins. */
async function open(page: Page, props: string): Promise<void> {
    await boot(page);
    const cells = tbl([1800, 1800, 1800], labels(3, 3).map((r) => r.map((c) => p(c))));
    const pr = `<w:tblPr>${props}<w:tblW w:w="5400" w:type="dxa"/></w:tblPr>`;
    const table = cells.replace('<w:tbl>', `<w:tbl>${pr}`);
    await openDocx(page, 'margins.docx', storedDocx(documentXml(p('before') + table + p('after'))));
    await settle(page);
}

/** Where the text of cell `(row, col)` begins, in CSS px. */
async function textStart(page: Page, row: number, col: number): Promise<{ x: number; y: number }> {
    const rect = await caretRectAt(page, inCell(TABLE, row, col));
    const ratio = await page.evaluate(() => devicePixelRatio);
    return { x: rect.x / ratio, y: rect.y / ratio };
}

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Table Properties' });
const box = (page: Page, group: string, side: string) =>
    dialog(page).getByRole('group', { name: group, exact: true }).getByRole('textbox', { name: side });

async function openProperties(page: Page): Promise<void> {
    await (await tableMenu(page, 'Table layout', 'Table Properties…')).click();
    await expect(dialog(page)).toBeVisible();
}

async function ok(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

test('the default margins of the cells move the text of every cell', async ({ page }) => {
    await open(page, '');
    const before = await savedXml(page);
    const [first, last] = [await textStart(page, 0, 0), await textStart(page, 2, 2)];

    await clickCell(page, [1, 1]);
    await openProperties(page);
    await expect(box(page, 'Default cell margins', 'Left')).toHaveValue('0');
    await box(page, 'Default cell margins', 'Left').fill('0.25 in');
    /* The cells have none of their own and show the table's. */
    await expect(box(page, 'Cell margins', 'Left')).toHaveValue('0.25 in');
    await expect(box(page, 'Cell margins', 'Left')).toBeDisabled();
    await ok(page);

    /* 18 pt are 24 px. */
    expect((await textStart(page, 0, 0)).x - first.x).toBeCloseTo(24, 0);
    expect((await textStart(page, 2, 2)).x - last.x).toBeCloseTo(24, 0);
    const xml = await savedXml(page);
    expect(xml.match(/<w:tblCellMar>.*?<\/w:tblCellMar>/g)).toHaveLength(1);
    expect(xml).toMatch(/<w:tblCellMar><w:(left|start) w:w="360" w:type="dxa"\/><\/w:tblCellMar>/);
    expect(xml).not.toContain('w:tcMar');

    /* A number that is none is said by its side, and nothing is changed. */
    await openProperties(page);
    await box(page, 'Default cell margins', 'Bottom').fill('some');
    await dialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(dialog(page).getByRole('alert')).toContainText('Default cell margin, bottom');
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    expect(await savedXml(page)).toBe(xml);

    await press(page, 'Control+z');
    expect(await savedXml(page)).toBe(before);
});

test('two cells get margins of their own, by the keyboard, and lose them', async ({ page }) => {
    await open(page, '');
    const before = await savedXml(page);
    const [own, other] = [await textStart(page, 1, 0), await textStart(page, 2, 0)];

    await dragCells(page, [1, 0], [1, 1]);
    await openProperties(page);
    const same = dialog(page).getByRole('checkbox', { name: 'Same margins as the whole table' });
    await expect(same).toBeChecked();
    await same.focus();
    await page.keyboard.press('Space');
    await expect(same).not.toBeChecked();
    await page.keyboard.press('Tab');
    await expect(box(page, 'Cell margins', 'Top')).toBeFocused();
    await page.keyboard.type('6');
    await page.keyboard.press('Tab');
    await expect(box(page, 'Cell margins', 'Left')).toBeFocused();
    await page.keyboard.type('12');
    await ok(page);

    const now = await textStart(page, 1, 0);
    expect(now.x - own.x).toBeCloseTo(16, 0);
    expect(now.y - own.y).toBeCloseTo(8, 0);
    expect((await textStart(page, 2, 0)).x).toBeCloseTo(other.x, 1);
    const xml = await savedXml(page);
    expect(xml.match(/<w:tcMar>/g)).toHaveLength(2);
    expect(xml).not.toContain('w:tblCellMar');

    /* One with and one without margins of its own share no answer. */
    await dragCells(page, [1, 1], [1, 2]);
    await openProperties(page);
    expect(await same.evaluate((el: HTMLInputElement) => el.indeterminate)).toBe(true);
    await expect(box(page, 'Cell margins', 'Left')).toHaveValue('');
    await expect(box(page, 'Cell margins', 'Right')).toHaveValue('0');
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();

    await dragCells(page, [1, 0], [1, 1]);
    await openProperties(page);
    await expect(same).not.toBeChecked();
    await expect(box(page, 'Cell margins', 'Top')).toHaveValue('6');
    await same.check();
    await expect(box(page, 'Cell margins', 'Top')).toBeDisabled();
    await expect(box(page, 'Cell margins', 'Top')).toHaveValue('0');
    await ok(page);
    expect(await savedXml(page)).toBe(before);

    await press(page, 'Control+z');
    expect(await savedXml(page)).toBe(xml);
    await press(page, 'Control+z');
    expect(await savedXml(page)).toBe(before);
});

test('in a right-to-left table Right is where a line begins', async ({ page }) => {
    await open(page, '<w:bidiVisual/>');
    const first = await textStart(page, 0, 0);
    await clickCell(page, [0, 0]);
    await openProperties(page);
    await box(page, 'Default cell margins', 'Left').fill('18');
    await ok(page);
    /* `left` in the file is the side a line begins on: Right on this page. */
    const xml = await savedXml(page);
    expect(xml).toMatch(/<w:tblCellMar><w:(right|end) w:w="360" w:type="dxa"\/><\/w:tblCellMar>/);
    /* The paragraph is left to right, so its text begins at the left. */
    expect((await textStart(page, 0, 0)).x - first.x).toBeCloseTo(24, 0);
    await page.locator(INPUT).focus();
    await press(page, 'Control+z');
    expect(await savedXml(page)).not.toContain('w:tblCellMar');
});
