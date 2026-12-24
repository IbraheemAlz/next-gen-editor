import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { docxPackage, sectPr } from './helpers/picture-docx';
import { openDocx, openTableMenu, p, tbl } from './helpers/tables';

/* Issue #1071 - an edit in a table used to send the whole table to the screen
 * reader's mirror, which rebuilt its DOM: the reader lost its place in the
 * table with every letter typed into it. Now the mirror gets the rows that
 * changed, and the others stay the nodes they were.
 *
 * Real keys and menus; the mirror is plain DOM, valid under headless Chrome. */

const ROWS = 60;
const COLS = 3;

/** What the mirror's table shows: each row's text, whether its element is one
 *  of those marked by `mark`, and the row number its cells carry. */
const shown = (page: Page) =>
    page.locator('.a11y-mirror table').evaluate((table) =>
        [...(table as HTMLTableElement).rows].map((row) => ({
            text: [...row.cells].map((c) => c.textContent),
            same: (row as any).__same === true,
            numbers: [...new Set([...row.cells].map((c) => c.dataset.row))],
        })),
    );

const mark = (page: Page) =>
    page.locator('.a11y-mirror table').evaluate((table) => {
        for (const row of (table as HTMLTableElement).rows) (row as any).__same = true;
    });

/** The rows whose elements are new since `mark`; every row has its number. */
async function rebuilt(page: Page): Promise<number[]> {
    const rows = await shown(page);
    rows.forEach((row, r) => expect(row.numbers, `row ${r}`).toEqual([String(r)]));
    return rows.flatMap((row, r) => (row.same ? [] : [r]));
}

const textOf = async (page: Page, row: number, col: number) => (await shown(page))[row]?.text[col];

test('an edit in a table renews its own row in the mirror', async ({ page }) => {
    await boot(page);
    const cells = Array.from({ length: ROWS }, (_, r) =>
        Array.from({ length: COLS }, (_, c) => p(`r${r}c${c}`)),
    );
    const body = `${tbl(Array(COLS).fill(3000), cells)}${p('Below')}${sectPr(1440)}`;
    await openDocx(page, 'rows.docx', docxPackage({ body }));
    await expect(page.locator('.a11y-mirror')).toContainText(`r${ROWS - 1}c0`);
    await settle(page);
    await mark(page);

    /* A letter in the second row. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('End');
    await page.keyboard.type('x');
    await expect.poll(() => textOf(page, 1, 0)).toBe('r1c0x');
    expect(await rebuilt(page)).toEqual([1]);

    /* A row above it, from the table's menu: the rows behind only get their
       new number. */
    await mark(page);
    await openTableMenu(page);
    await page.getByRole('menuitem', { name: 'Insert row above' }).click();
    await expect.poll(async () => (await shown(page)).length).toBe(ROWS + 1);
    expect(await textOf(page, 2, 0)).toBe('r1c0x');
    expect(await rebuilt(page)).toEqual([1]);

    /* And gone again. */
    await mark(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await shown(page)).length).toBe(ROWS);
    expect(await rebuilt(page)).toEqual([]);
    expect(await textOf(page, 1, 0)).toBe('r1c0x');
    expect(await textOf(page, ROWS - 1, COLS - 1)).toBe(`r${ROWS - 1}c${COLS - 1}`);

    /* A letter in the paragraph below the table leaves the table alone. */
    await page.keyboard.press('Control+End');
    await page.keyboard.type('!');
    await expect(page.locator('.a11y-mirror')).toContainText('Below!');
    expect(await rebuilt(page)).toEqual([]);
});

/** What Chrome gives a screen reader of the mirror's table: the roles from the
 *  table down, one string per distinct way to a cell, and how many of each. */
async function tableRoles(page: Page): Promise<Record<string, number>> {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Accessibility.enable');
    const { nodes } = await cdp.send('Accessibility.getFullAXTree');
    await cdp.detach();
    const byId = new Map(nodes.map((n) => [n.nodeId, n]));
    const ways: Record<string, number> = {};
    const walk = (id: string, way: string[]): void => {
        const n = byId.get(id);
        if (!n) return;
        const here = n.ignored ? way : [...way, String(n.role?.value)];
        if (here.at(-1) === 'gridcell') {
            const key = here.join(' > ');
            ways[key] = (ways[key] ?? 0) + 1;
            return;
        }
        for (const child of n.childIds ?? []) walk(child, here);
    };
    const mirror = nodes.find((n) => n.role?.value === 'document' && n.name?.value === 'Document');
    for (const child of mirror?.childIds ?? []) walk(child, []);
    return ways;
}

test('laid out as blocks, the mirrored table is a table to a screen reader', async ({ page }) => {
    await boot(page);
    const cells = [
        [p('a'), p('b')],
        [p('c'), p('d')],
    ];
    await openDocx(page, 'roles.docx', docxPackage({ body: tbl([3000, 3000], cells) + sectPr(1440) }));
    await expect(page.locator('.a11y-mirror table')).toBeAttached();
    expect(await tableRoles(page)).toEqual({ 'table > rowgroup > row > gridcell': 4 });
});
