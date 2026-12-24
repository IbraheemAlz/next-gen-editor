import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { dragCells, openTable } from './helpers/cells';

/* Issue #1130 - cells selected with the mouse are covered whole, as in Word:
 * a cell without text shows that it is selected, a short one is as high as
 * its row, and no white is left between two of them. */

test.use({ viewport: { width: 1280, height: 1100 } });

interface Box {
    x: number;
    y: number;
    width: number;
    height: number;
}

/** What is highlighted on the page, row by row. */
async function highlighted(page: Page): Promise<Box[]> {
    await settle(page);
    const boxes = await page
        .locator('.selection-rect')
        .evaluateAll((all) =>
            all.map((el) => {
                const { x, y, width, height } = el.getBoundingClientRect();
                return { x, y, width, height };
            }),
        );
    return boxes.sort((a, b) => a.y - b.y || a.x - b.x);
}

test('selected cells are covered to their borders, an empty one too', async ({ page }) => {
    await boot(page);
    await openTable(page, [
        ['a1', '', 'a3'],
        ['b1', 'a cell whose text needs more lines than the one beside it', 'b3'],
        ['c1', 'c2', 'c3'],
    ]);
    await dragCells(page, [0, 0], [1, 1]);

    const boxes = await highlighted(page);
    expect(boxes).toHaveLength(4);
    const [a1, empty, b1, tall] = boxes as [Box, Box, Box, Box];
    /* As wide as the column, whatever stands in the cell. */
    expect([b1.x, b1.width]).toEqual([a1.x, a1.width]);
    expect([tall.x, tall.width]).toEqual([empty.x, empty.width]);
    expect(empty.width).toBeGreaterThan(20);
    expect(empty.x).toBeCloseTo(a1.x + a1.width, 1);
    expect(b1.y).toBeCloseTo(a1.y + a1.height, 1);
    expect(b1.height).toBe(tall.height);
    expect(b1.height).toBeGreaterThan(a1.height + 10);

    /* One cell more, one box more; a caret, none. */
    await dragCells(page, [0, 0], [1, 2]);
    expect(await highlighted(page)).toHaveLength(6);
    await page.keyboard.press('ArrowRight');
    expect(await highlighted(page)).toHaveLength(0);
});
