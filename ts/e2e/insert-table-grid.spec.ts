/*
 * Issue #1049 - Insert > Table offers a grid of sizes like Word's, and a
 * dialog for a larger table. Where the table goes is
 * insert-table-at-caret.spec.ts.
 */
import { expect, test, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';

const INPUT = 'textarea[data-nge-hidden-input]';

const button = (page: Page) => page.getByRole('button', { name: 'Insert table' });
const square = (page: Page, name: string) =>
    page.getByRole('menuitem', { name: `${name} table`, exact: true });
const marked = (page: Page) => page.locator('[data-marked="true"]');

/** [rows, columns] of every table of the document. */
const tables = (page: Page) =>
    page
        .locator('.a11y-mirror table')
        .evaluateAll((all) =>
            all.map((t) => [
                (t as HTMLTableElement).rows.length,
                (t as HTMLTableElement).rows[0]?.cells.length,
            ]),
        );

test.beforeEach(async ({ page }) => {
    await boot(page);
    await openTab(page, 'Insert');
    await page.locator(INPUT).focus();
});

test('the squares up to the pointer are marked and a click inserts that size', async ({ page }) => {
    await button(page).click();
    await square(page, '7 × 4').hover();
    await expect(page.getByText('7 × 4 table', { exact: true })).toBeVisible();
    await expect(marked(page)).toHaveCount(28);
    await square(page, '2 × 5').hover();
    await expect(marked(page)).toHaveCount(10);
    await square(page, '7 × 4').click();
    await settle(page);
    await expect.poll(() => tables(page)).toEqual([[4, 7]]);
    await expect(square(page, '7 × 4')).toHaveCount(0);

    /* The next letter goes into its first cell. */
    await page.keyboard.type('x');
    await settle(page);
    await expect(page.locator('.a11y-mirror td').first()).toHaveText('x');
});

test('a press that ends on another square inserts that one', async ({ page }) => {
    await button(page).click();
    await square(page, '1 × 1').hover();
    await page.mouse.down();
    await square(page, '3 × 2').hover();
    await page.mouse.up();
    await expect.poll(() => tables(page)).toEqual([[2, 3]]);
});

test('the arrow keys choose, from right to left too', async ({ page }) => {
    await button(page).focus();
    await page.keyboard.press('Enter');
    await expect(square(page, '1 × 1')).toBeFocused();
    for (const key of ['ArrowRight', 'ArrowRight', 'ArrowDown', 'ArrowLeft']) {
        await page.keyboard.press(key);
    }
    await expect(square(page, '2 × 2')).toBeFocused();
    await expect(marked(page)).toHaveCount(4);

    /* Past the last row stands the dialog's item; nothing is marked there. */
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: 'Insert Table...' })).toBeFocused();
    await expect(marked(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(button(page)).toBeFocused();
    await settle(page);
    expect(await tables(page)).toEqual([]);

    await page.evaluate(() => (document.documentElement.dir = 'rtl'));
    await page.keyboard.press('Enter');
    for (const key of ['ArrowLeft', 'ArrowLeft', 'ArrowDown']) await page.keyboard.press(key);
    await expect(square(page, '3 × 2')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect.poll(() => tables(page)).toEqual([[2, 3]]);
});

test('the dialog takes any size a table can have', async ({ page }) => {
    await button(page).click();
    await page.getByRole('menuitem', { name: 'Insert Table...' }).click();
    const dialog = page.getByRole('dialog', { name: 'Insert Table' });
    await expect(dialog.getByLabel('Columns')).toHaveValue('5');
    await expect(dialog.getByLabel('Rows')).toHaveValue('2');

    await dialog.getByLabel('Columns').fill('64');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog.getByRole('alert')).toHaveText('Enter a number of columns from 1 to 63.');

    await dialog.getByLabel('Columns').fill('12');
    await dialog.getByLabel('Rows').fill('9');
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => tables(page)).toEqual([[9, 12]]);
    await page.keyboard.press('Control+z');
    await expect.poll(() => tables(page)).toEqual([]);
});
