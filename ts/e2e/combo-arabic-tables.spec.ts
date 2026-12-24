import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import {
    blank,
    caret,
    keys,
    oneStep,
    sameAfterReopening,
    spoken,
    type,
    withPictures,
    xmlOf,
} from './helpers/arabic';
import { block, caretRectAt, drag, inCell, pickTableSize } from './helpers/tables';

/* An Arabic document from the first word to the printed page, part 5: a table
 * put in from an Arabic line, whose columns run from the right. */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

const GOODS = [
    ['الصنف', 'الكمية', 'التاريخ'],
    ['تمر', '1,250', '24/12/2026'],
    ['أرز', '90', '3/1/2026'],
    ['قهوة', '٧٠٠', '15/6/2025'],
];

/** A line of Arabic and under it `GOODS`, typed cell by cell with Tab. */
async function goods(page: Page): Promise<void> {
    await blank(page);
    await type(page, 'جدول المبيعات');
    await pickTableSize(page, 3, 4);
    for (const [i, word] of GOODS.flat().entries()) {
        if (i > 0) await keys(page, 'Tab');
        await type(page, word);
    }
}

/** The table as it is read: row by row, each from its first cell. */
const table = (page: Page): Promise<string[][]> =>
    page.evaluate(() =>
        [...document.querySelectorAll('.a11y-mirror [role="row"], .a11y-mirror tr')].map((row) =>
            [...row.querySelectorAll('[role="cell"], [role="columnheader"], td, th')].map(
                (cell) => cell.textContent ?? '',
            ),
        ),
    );

/** The caret in the first letter of a cell, by a click. */
async function into(page: Page, row: number, col: number): Promise<void> {
    const at = await caretRectAt(page, inCell(block(1), row, col));
    const canvas = (await page.locator('.editor-page canvas').first().boundingBox())!;
    await page.mouse.click(canvas.x + at.x + at.w - 2, canvas.y + at.y + at.h / 2);
    await settle(page);
}

test('columns run from the right: Tab and the arrows go left, a new column lands on the side its button names', async ({
    page,
}) => {
    await goods(page);
    expect(await table(page)).toEqual(GOODS);
    expect((await spoken(page)).every((line) => line.startsWith('rtl'))).toBe(true);
    expect(await xmlOf(page)).toContain('<w:bidiVisual/>');
    const x = async (row: number, col: number): Promise<number> =>
        (await caretRectAt(page, inCell(block(1), row, col))).x;
    expect(await x(0, 0)).toBeGreaterThan((await x(0, 1)) + 50);
    expect(await x(0, 1)).toBeGreaterThan((await x(0, 2)) + 50);

    /* Left at the end of a cell enters the one on its left, Right goes back. */
    await into(page, 0, 0);
    await keys(page, 'End', 'ArrowLeft');
    expect((await caret(page))!.x).toBeCloseTo(await x(0, 1), 0);
    await into(page, 0, 1);
    await keys(page, 'Home', 'ArrowRight');
    expect((await caret(page))!.x).toBeGreaterThan((await x(0, 1)) + 50);

    await into(page, 0, 1);
    await oneStep(page, () => press(page, 'Table', 'Insert column left'));
    expect((await table(page))[0]).toEqual(['الصنف', 'الكمية', '', 'التاريخ']);
    await keys(page, 'Control+z');
    await into(page, 0, 1);
    await oneStep(page, () => press(page, 'Table', 'Insert column right'));
    expect((await table(page))[0]).toEqual(['الصنف', '', 'الكمية', 'التاريخ']);
    await sameAfterReopening(page);
});

test('#1249: a letter typed after Merge cells leaves the next cell alone', async ({ page }) => {
    await goods(page);
    const [a, b] = [
        await caretRectAt(page, inCell(block(1), 0, 0)),
        await caretRectAt(page, inCell(block(1), 0, 1)),
    ];
    await drag(page, { x: a.x - 5, y: a.y + a.h / 2 }, { x: b.x - 25, y: b.y + b.h / 2 });
    await press(page, 'Table', 'Merge cells');
    await type(page, 'ز');
    const [first] = await table(page);
    expect(first!.at(-1), 'the cell beside the merged ones').toBe('التاريخ');
});

test('sorted by the alphabet, by a number and by a date; Arabic digits count as numbers', async ({
    page,
}) => {
    await goods(page);
    const sort = async (column: string, kind: string, order: string): Promise<string[]> => {
        await press(page, 'Home', 'Sort');
        const dialog = page.getByRole('dialog', { name: 'Sort' });
        await dialog.getByRole('checkbox', { name: 'My list has a header row' }).check();
        await dialog.getByLabel('Sort by column').selectOption(column);
        await dialog.getByLabel('Sort by type').selectOption(kind);
        await dialog.getByLabel('Sort by order').selectOption(order);
        await dialog.getByRole('button', { name: 'OK' }).click();
        await settle(page);
        const [heading, ...rows] = await table(page);
        expect(heading, 'the heading stays').toEqual(GOODS[0]);
        return rows.map((row) => row[0]!);
    };
    expect(await sort('Column 1', 'Text', 'asc')).toEqual(['أرز', 'تمر', 'قهوة']);
    expect(await sort('Column 2', 'Number', 'asc')).toEqual(['أرز', 'قهوة', 'تمر']);
    await oneStep(page, () => sort('Column 3', 'Date', 'desc'));
    expect((await table(page)).map((row) => row[0])).toEqual(['الصنف', 'تمر', 'أرز', 'قهوة']);
    await sameAfterReopening(page);
});
