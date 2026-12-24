import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { dragCells, INPUT, labels, mirrorRows, openTable, tableMenu } from './helpers/cells';
import { savedXml } from './helpers/clipboard';
import { setTracking } from './helpers/review';
import { openDocx, p, tbl } from './helpers/tables';

/* Issue #920 - Insert > Table > Convert Text to Table and Table Layout >
 * Convert to Text, by real clicks and keys. */

test.use({ viewport: { width: 1280, height: 1000 } });

const toTable = (page: Page): Locator =>
    page.getByRole('dialog', { name: 'Convert Text to Table' });
const toText = (page: Page): Locator =>
    page.getByRole('dialog', { name: 'Convert Table to Text' });

/** The entry of Insert > Table. */
async function convertEntry(page: Page): Promise<Locator> {
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: 'Insert table', exact: true }).click();
    return page.getByRole('menuitem', { name: 'Convert Text to Table...' });
}

async function press(page: Page, key: string): Promise<void> {
    await page.locator(INPUT).press(key);
    await settle(page);
}

const lines = async (page: Page) => (await documentText(page)).split('\n');

test('typed lines become a table and text again, a Ctrl+Z each', async ({ page }) => {
    await boot(page);
    await press(page, 'Control+a');
    for (const [i, row] of [['name', 'price'], ['tea', '9'], ['milk', '10', 'l']].entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        for (const [n, field] of row.entries()) {
            if (n > 0) await page.keyboard.press('Tab');
            await page.keyboard.type(field);
        }
    }
    await settle(page);
    /* Nothing selected: the entry says what is missing. */
    const entry = await convertEntry(page);
    await expect(entry).toBeDisabled();
    await expect(entry).toHaveAttribute('title', /Select the text/);
    await page.keyboard.press('Escape');

    await press(page, 'Control+a');
    await (await convertEntry(page)).click();
    const dialog = toTable(page);
    await expect(dialog.getByLabel('Separate text at')).toHaveValue('TAB');
    await expect(dialog.getByLabel('Number of columns')).toHaveValue('3');
    await expect(dialog.getByRole('status')).toHaveText('3');
    await dialog.getByLabel('Number of columns').press('Enter');
    await expect(dialog).toBeHidden();
    expect(await mirrorRows(page)).toEqual([
        ['name', 'price', ''],
        ['tea', '9', ''],
        ['milk', '10', 'l'],
    ]);

    /* The table is selected: its tools have it at once. */
    await (await tableMenu(page, 'Table layout', 'Convert to Text…')).click();
    await toText(page).getByLabel('Separate text with').selectOption('COMMA');
    /* Enter is OK in the list, too. */
    await toText(page).getByLabel('Separate text with').press('Enter');
    await expect(toText(page)).toBeHidden();
    await settle(page);
    expect(await mirrorRows(page)).toEqual([]);
    /* The focus is in the text again, and one step goes back at a time. */
    await expect(page.locator(INPUT)).toBeFocused();
    expect((await lines(page)).slice(0, 3)).toEqual(['name,price,', 'tea,9,', 'milk,10,l']);
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toHaveLength(3);
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual([]);
    expect(await lines(page)).toEqual(['name\tprice', 'tea\t9', 'milk\t10\tl']);
});

test('Arabic text by a character of one’s own, in fewer columns', async ({ page }) => {
    const ar = (t: string) =>
        `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>${t}</w:t></w:r></w:p>`;
    await boot(page);
    await openDocx(page, 'ar.docx', storedDocx(documentXml(ar('تفاح؛ موز؛ تمر') + ar('خبز'))));
    await press(page, 'Control+a');
    await (await convertEntry(page)).click();
    const dialog = toTable(page);
    /* No tab, no comma: a paragraph a cell. */
    await expect(dialog.getByLabel('Separate text at')).toHaveValue('PARAGRAPH');
    await dialog.getByLabel('Separate text at').selectOption('OTHER');
    const list = await dialog.getByLabel('Separate text at').boundingBox();
    expect(list?.width, 'the choice stays readable beside its box').toBeGreaterThan(80);
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog.getByRole('alert')).toHaveText(/Type the character/);
    await dialog.getByLabel('Other separator').pressSequentially('؛');
    await expect(dialog.getByLabel('Number of columns')).toHaveValue('3');
    await dialog.getByLabel('Number of columns').fill('99');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog.getByRole('alert')).toHaveText(/from 1 to 63/);
    await dialog.getByLabel('Number of columns').fill('2');
    await expect(dialog.getByRole('alert')).toHaveText('');
    await expect(dialog.getByRole('status')).toHaveText('as needed');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toBeHidden();
    expect(await mirrorRows(page)).toEqual([
        ['تفاح', ' موز'],
        [' تمر', ''],
        ['خبز', ''],
    ]);
    expect(await savedXml(page)).toContain('<w:bidiVisual/>');
});

test('the selected rows become text, the others stay a table', async ({ page }) => {
    await boot(page);
    await openTable(page, labels(4, 2));
    await dragCells(page, [1, 0], [2, 1]);
    await (await tableMenu(page, 'Table layout', 'Convert to Text…')).click();
    await expect(toText(page).getByLabel('Separate text with')).toHaveValue('TAB');
    await toText(page).getByRole('button', { name: 'OK' }).click();
    await expect(toText(page)).toBeHidden();
    await settle(page);
    const tables = await page.locator('.a11y-mirror > table').count();
    expect(tables).toBe(2);
    expect(await lines(page)).toEqual(expect.arrayContaining(['r1c0\tr1c1', 'r2c0\tr2c1']));

    /* Review mode has no record for it: both tools say so. */
    await press(page, 'Control+z');
    await dragCells(page, [1, 0], [2, 1]);
    await setTracking(page, true);
    const entry = await tableMenu(page, 'Table layout', 'Convert to Text…');
    await expect(entry).toBeDisabled();
    await expect(entry).toHaveAttribute('title', /cannot be tracked/);
});

test('what cannot be converted is said in the dialog, once', async ({ page }) => {
    await boot(page);
    const body = p('one') + tbl([1800], [[p('cell')]]) + p('two');
    await openDocx(page, 'mixed.docx', storedDocx(documentXml(body)));
    await press(page, 'Control+a');
    await (await convertEntry(page)).click();
    await toTable(page).getByRole('button', { name: 'OK' }).click();
    await expect(toTable(page).getByRole('alert')).toHaveText(/with a table in it/);
    await expect(page.locator('[data-nge-toast="error"]')).toHaveCount(0);
    await toTable(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(toTable(page)).toBeHidden();
    expect(await mirrorRows(page)).toEqual([['cell']]);
});
