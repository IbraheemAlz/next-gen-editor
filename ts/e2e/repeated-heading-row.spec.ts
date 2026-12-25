import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { docxPackage, sectPr } from './helpers/picture-docx';
import { openDocx, openTableMenu, p, tbl } from './helpers/tables';

/* Issue #1072 - a table of several pages whose heading row stands on each of
 * them. Behind the last row of a page Down went into the copy of the heading
 * row, which is the row on page 1: the caret jumped there, page 2 could not be
 * reached, and Shift+Down with "Delete row" took dozens of rows.
 *
 * Real keys, clicks and menus; the text is read off the screen reader's
 * mirror, which is plain DOM. */

const ROWS = 90;
const COLS = 3;
/** Ninety keys on a busy machine. */
const SLOW = { timeout: 60_000 };

async function openTable(page: Page): Promise<void> {
    await boot(page);
    const cells = Array.from({ length: ROWS }, (_, r) =>
        Array.from({ length: COLS }, (_, c) => p(`r${r}c${c}`)),
    );
    const table = tbl(Array(COLS).fill(3000), cells).replace(
        '<w:tr>',
        '<w:tr><w:trPr><w:tblHeader/></w:trPr>',
    );
    await openDocx(page, 'rows.docx', docxPackage({ body: `${table}${p('Below')}${sectPr(1440)}` }));
    await expect(page.locator('.a11y-mirror')).toContainText(`r${ROWS - 1}c0`);
    await settle(page);
    await page.keyboard.press('Control+Home');
    /* The window goes along to the top, once the caret is there. */
    await settle(page);
}

/** The text of the first column, row by row. */
const firstColumn = (page: Page): Promise<string[]> =>
    page
        .locator('.a11y-mirror table')
        .evaluate((t) => [...(t as HTMLTableElement).rows].map((r) => r.cells[0]!.textContent ?? ''));

/** The rows whose first cell holds `letter`, once the engine has done all that
 * was asked of it before. */
const rowsWith = async (page: Page, letter: string): Promise<number[]> => {
    await settle(page);
    return (await firstColumn(page)).flatMap((text, r) => (text.includes(letter) ? [r] : []));
};

async function press(page: Page, key: string, times: number): Promise<void> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
}

test('Down and Up go through the whole table, row by row', async ({ page }) => {
    await openTable(page);
    await press(page, 'ArrowDown', ROWS - 1);
    await page.keyboard.type('x');
    await expect.poll(() => rowsWith(page, 'x'), SLOW).toEqual([ROWS - 1]);
    await press(page, 'ArrowUp', ROWS - 2);
    await page.keyboard.type('y');
    await expect.poll(() => rowsWith(page, 'y'), SLOW).toEqual([1]);
});

test('Shift+Down over a page end selects the rows it passes, and Delete row takes no other', async ({
    page,
}) => {
    await openTable(page);
    await press(page, 'ArrowDown', 40);
    await press(page, 'Shift+ArrowDown', 20);
    await openTableMenu(page);
    await page.getByRole('menuitem', { name: 'Delete row', exact: true }).click();
    const kept = Array.from({ length: ROWS }, (_, r) => r).filter((r) => r < 40 || r > 60);
    await expect.poll(() => firstColumn(page), SLOW).toEqual(kept.map((r) => `r${r}c0`));
});

test('a click on the heading row of page 2 stays on page 2', async ({ page }) => {
    await openTable(page);
    const second = page.locator('.editor-page[data-page-index="1"]');
    await second.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    await settle(page);
    const before = (await second.boundingBox())!;
    /* One inch of margin, then the heading row: 3000 twips to a cell. */
    const inch = before.width / 8.5;
    await page.mouse.click(before.x + 1.5 * inch, before.y + 1.08 * inch);
    await settle(page);
    await page.keyboard.type('z');
    await expect.poll(async () => (await rowsWith(page, 'z')).length, SLOW).toBe(1);
    const [row] = await rowsWith(page, 'z');
    expect(row, 'the first row below it, not the one on page 1').toBeGreaterThan(20);
    expect((await second.boundingBox())!.y).toBeCloseTo(before.y, 0);
});
