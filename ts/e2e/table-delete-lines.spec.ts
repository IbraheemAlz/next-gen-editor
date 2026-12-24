import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import {
    clickCell,
    deleteOnTab,
    dragCells,
    labels,
    mirrorRows,
    openTable,
    press,
    tableMenu,
} from './helpers/cells';
import { reviewRows, setTracking } from './helpers/review';

/* Issue #1064 - "Delete row" / "Delete column" with several rows or columns
 * selected deletes every one the selection touches, in one undo step, from
 * the Table tab and from the context menu. Cells are selected with the
 * mouse; what is left is read off the accessibility mirror. */

test.use({ viewport: { width: 1280, height: 1400 } });

const all = labels(5, 3);
const rows = (...keep: number[]) => keep.map((r) => all[r]);

/** The context menu's entry, opened where the pointer is. */
async function contextMenu(page: Page, name: string): Promise<void> {
    const over = await page.locator('.selection-rect, .caret').first().boundingBox();
    await page.mouse.click(over!.x + 3, over!.y + over!.height / 2, { button: 'right' });
    await page.getByRole('menuitem', { name, exact: true }).click();
    await settle(page);
}

test('three selected rows go with one press, and one Ctrl+Z brings them back', async ({ page }) => {
    await boot(page);
    await openTable(page, all);
    await dragCells(page, [1, 0], [3, 1]);
    await deleteOnTab(page, 'row');
    expect(await mirrorRows(page)).toEqual(rows(0, 4));

    /* The caret stands in the row that took their place. */
    await press(page, 'x');
    expect((await mirrorRows(page))[1]).toEqual(['xr4c0', 'r4c1', 'r4c2']);
    await press(page, 'Control+z');
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(all);
});

test('selected columns go together, from the context menu too', async ({ page }) => {
    await boot(page);
    await openTable(page, all);
    await dragCells(page, [0, 1], [1, 2]);
    await contextMenu(page, 'Delete column');
    expect(await mirrorRows(page)).toEqual(all.map((r) => [r[0]]));
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(all);

    await dragCells(page, [2, 0], [1, 0]);
    await contextMenu(page, 'Delete row');
    expect(await mirrorRows(page)).toEqual(rows(0, 3, 4));

    /* All that is left, selected: the table goes. */
    await dragCells(page, [0, 0], [2, 2]);
    await deleteOnTab(page, 'row');
    expect(await mirrorRows(page)).toEqual([]);
    await expect(page.getByRole('tab', { name: 'Table', exact: true })).toHaveCount(0);
});

test('while changes are tracked the rows are recorded and the column entry says why not', async ({ page }) => {
    await boot(page);
    await openTable(page, all);
    await setTracking(page, true);
    await dragCells(page, [1, 0], [2, 1]);
    await deleteOnTab(page, 'row');
    expect(await mirrorRows(page)).toHaveLength(5);
    await expect(reviewRows(page).first()).toBeVisible();

    await clickCell(page, [4, 0]);
    const column = await tableMenu(page, 'Delete', 'Delete column');
    await expect(column).toBeDisabled();
    await expect(column).toHaveAttribute('title', /Track Changes/);
    await page.keyboard.press('Escape');

    await setTracking(page, false);
    await expect(await tableMenu(page, 'Delete', 'Delete column')).toBeEnabled();
});
