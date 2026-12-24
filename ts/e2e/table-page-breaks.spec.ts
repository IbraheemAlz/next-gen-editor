import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { docxPackage, sectPr } from './helpers/picture-docx';
import { openDocx, p, tbl } from './helpers/tables';

/* Where a table breaks at the end of a page: rows that keep with the next one
 * go on together (issue #156), rows that a merged cell ties together do not
 * have to (#168), and a table inside a cell goes on like any other (#159:
 * what had no room was cut off).
 *
 * Every line is 12 pt high, so a page has 58. Real keys; the place is the
 * caret's, the text is read off the screen reader's mirror. */

const LINE = '<w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="exact"/>';
/** Seventy keys on a busy machine. */
const SLOW = { timeout: 60_000 };

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    const docx = docxPackage({ body: `${body}${p('Below', LINE)}${sectPr(1440)}` });
    await openDocx(page, 'breaks.docx', docx);
    await expect(page.locator('.a11y-mirror')).toContainText('Below');
    await settle(page);
    await page.keyboard.press('Control+Home');
}

async function press(page: Page, key: string, times: number): Promise<void> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
    await settle(page);
}

const caretOn = (page: Page, index: number): Locator =>
    page.locator(`.editor-page[data-page-index="${index}"] .caret`);

/** Type `letter` where the caret is: which rows of `table` hold it then. */
async function rowsTypedIn(page: Page, table: string, letter: string): Promise<number[]> {
    await page.keyboard.type(letter);
    await settle(page);
    return page
        .locator(table)
        .evaluate(
            (t, letter) =>
                [...(t as HTMLTableElement).rows].flatMap((row, r) =>
                    row.textContent!.includes(letter) ? [r] : [],
                ),
            letter,
        );
}

const numbers = (n: number): number[] => Array.from({ length: n }, (_, r) => r);

test('rows that keep with the next one go to the next page together', async ({ page }) => {
    const above = numbers(56).map((i) => p(`line ${i}`, LINE));
    const rows = numbers(4).map((r) => [p(`r${r}`, `${r < 3 ? '<w:keepNext/>' : ''}${LINE}`)]);
    await open(page, above.join('') + tbl([4000], rows));
    await press(page, 'ArrowDown', 55);
    await expect(caretOn(page, 0)).toBeVisible(SLOW);
    await press(page, 'ArrowDown', 1);
    await expect(caretOn(page, 1), 'two of its rows would have room on page 1').toBeVisible(SLOW);
    expect(await rowsTypedIn(page, '.a11y-mirror table', 'x')).toEqual([0]);
});

test('a page is filled with the rows of a merged cell, which goes on on the next one', async ({
    page,
}) => {
    const rows = numbers(80).map((r): Array<string | [string, string]> => [
        r % 10
            ? ['<w:vMerge/>', p('', LINE)]
            : ['<w:vMerge w:val="restart"/>', p(`group ${r / 10}`, LINE)],
        p(`r${r}`, LINE),
    ]);
    await open(page, tbl([3000, 3000], rows));
    await press(page, 'Tab', 1);
    await press(page, 'ArrowDown', 57);
    await expect(caretOn(page, 0), 'the last line of page 1').toBeVisible(SLOW);
    expect(await rowsTypedIn(page, '.a11y-mirror table', 'x')).toEqual([57]);
    await press(page, 'ArrowDown', 1);
    await expect(caretOn(page, 1)).toBeVisible(SLOW);
    expect(await rowsTypedIn(page, '.a11y-mirror table', 'y')).toEqual([58]);
});

test('a table inside a cell goes on on the next page', async ({ page }) => {
    const inner = tbl(
        [4000],
        numbers(80).map((r) => [p(`n${r}`, LINE)]),
    );
    await open(page, tbl([9000], [[inner + p('', LINE)]]));
    await press(page, 'ArrowDown', 70);
    const caret = caretOn(page, 1);
    await expect(caret, 'row 70 was cut off below page 1').toBeVisible(SLOW);
    const [sheet, at] = [
        await page.locator('.editor-page[data-page-index="1"]').boundingBox(),
        await caret.boundingBox(),
    ];
    /* One inch of margin and twelve lines of a page of 842 pt. (The mirror
     * leaves a table in a cell out, #198: the caret's place tells the row.) */
    expect((at!.y - sheet!.y) / sheet!.height).toBeCloseTo((72 + 12 * 12) / 842, 2);
});
