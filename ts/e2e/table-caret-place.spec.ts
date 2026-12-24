import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle, viewAtRest, viewportScroll } from './helpers/editor';
import { clickCell, deleteOnTab, labels, mirrorRows, openTable, press } from './helpers/cells';
import { outline, savedXml } from './helpers/outline';

/* Issue #1104 - Delete row, column and table on the Table tab: the caret, and
 * with it the view, stays where they were. They used to go to the end of the
 * document. Where exactly is measured in Word for the web and Google Docs
 * (2026-12-24). What is typed next says where the caret is. */

const lines = async (page: Page): Promise<string[]> => outline(await savedXml(page));

test.beforeEach(({ page }) => boot(page));

test('behind a deleted table the next letter stands at the start of what followed', async ({
    page,
}) => {
    await openTable(page, labels(3, 3));
    await clickCell(page, [1, 1]);
    await deleteOnTab(page, 'table');
    await page.keyboard.type('X');
    await settle(page);
    expect(await lines(page)).toEqual(['before', 'Xafter']);
    /* Two steps back, and the caret is in its cell again. */
    await press(page, 'Control+z');
    await press(page, 'Control+z');
    expect(await lines(page)).toEqual(['before', '[table]', 'after']);
    await page.keyboard.type('Y');
    await expect.poll(async () => (await mirrorRows(page))[1]![1]).toBe('rY1c1');
});

for (const [what, cell, letters] of [
    /* The column that took the place, else the last one: its first cell. */
    ['column', [1, 1], [['r0c0', 'Xr0c2'], ['r1c0', 'r1c2'], ['r2c0', 'r2c2']]],
    ['column', [1, 2], [['r0c0', 'Xr0c1'], ['r1c0', 'r1c1'], ['r2c0', 'r2c1']]],
    /* The row that moved up, in the same column. */
    ['row', [1, 1], [['r0c0', 'r0c1', 'r0c2'], ['r2c0', 'Xr2c1', 'r2c2']]],
    /* Under the last row there is nothing: the end of the row above. */
    ['row', [2, 1], [['r0c0', 'r0c1', 'r0c2'], ['r1c0', 'r1c1', 'r1c2X']]],
] as const) {
    test(`a deleted ${what} leaves the caret beside it (from cell ${cell})`, async ({ page }) => {
        await openTable(page, labels(3, 3));
        await clickCell(page, [cell[0], cell[1]]);
        await deleteOnTab(page, what);
        await page.keyboard.type('X');
        await expect.poll(() => mirrorRows(page)).toEqual(letters);
        /* The letter and the deletion are one step each. */
        await press(page, 'Control+z');
        await press(page, 'Control+z');
        expect(await mirrorRows(page)).toEqual(labels(3, 3));
    });
}

test('a deleted column of a long table does not move the view', async ({ page }) => {
    await openTable(page, labels(38, 3));
    await clickCell(page, [34, 1]);
    await openTab(page, 'Table');
    await viewAtRest(page);
    const before = await viewportScroll(page);
    expect(before.scrollTop, 'the row is below the first screen').toBeGreaterThan(200);
    await deleteOnTab(page, 'column');
    await viewAtRest(page);
    expect((await viewportScroll(page)).scrollTop).toBe(before.scrollTop);
    /* The next letter shows where the caret is: in the first row. */
    await page.keyboard.type('X');
    await expect.poll(async () => (await mirrorRows(page))[0]).toEqual(['r0c0', 'Xr0c2']);
    await expect.poll(async () => (await viewportScroll(page)).scrollTop).toBeLessThan(before.scrollTop);
});
