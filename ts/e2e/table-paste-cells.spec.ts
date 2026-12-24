import { test, expect } from '@playwright/test';
import { clickCell, dragCells, labels, mirrorRows, openTable, press } from './helpers/cells';
import { copyKeys, count, editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';
import { ribbonTool } from './helpers/editor';
import { reviewRows, setTracking } from './helpers/review';

/* Issue #833 - cells copied with Ctrl+C and pasted with Ctrl+V into a table
 * take the places of the cells they land on, as in Word; the table grows
 * where they run past its edge, and one Ctrl+Z takes it all back. They used
 * to become a table inside the one cell. Real mouse, real keys, the real
 * clipboard; the result is read off the accessibility mirror. */

test.use({ viewport: { width: 1280, height: 1400 } });

const all = labels(3, 3);

test('a copied 2 x 2 block overwrites the cells from the caret on', async ({ context }) => {
    const page = await editorPage(context);
    await openTable(page, all);
    await dragCells(page, [0, 0], [1, 1]);
    await copyKeys(page, 'r0c0');
    await clickCell(page, [1, 1]);
    await pasteKeys(page);
    const pasted = [all[0], ['r1c0', 'r0c0', 'r0c1'], ['r2c0', 'r1c0', 'r1c1']];
    expect(await mirrorRows(page)).toEqual(pasted);

    /* The caret stands behind the last pasted text. */
    await press(page, 'x');
    expect((await mirrorRows(page))[2]).toEqual(['r2c0', 'r1c0', 'r1c1x']);
    await press(page, 'Control+z');
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(all);
});

test('past the last row and column the table grows', async ({ context }) => {
    const page = await editorPage(context);
    await openTable(page, all);
    await dragCells(page, [0, 0], [1, 1]);
    await copyKeys(page, 'r0c0');
    await clickCell(page, [2, 2]);
    await pasteKeys(page);
    expect(await mirrorRows(page)).toEqual([
        ['r0c0', 'r0c1', 'r0c2', ''],
        ['r1c0', 'r1c1', 'r1c2', ''],
        ['r2c0', 'r2c1', 'r0c0', 'r0c1'],
        ['', '', 'r1c0', 'r1c1'],
    ]);
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(all);
});

test('cells of another program fill the selected cells; text beside them stays a paste into one cell', async ({
    context,
}) => {
    const page = await editorPage(context);
    await openTable(page, all);
    /* As a spreadsheet writes them. */
    const cells = '<table><tr><td>12</td><td>مرحبا</td></tr></table>';
    await putOnClipboard(page, `<html><body>${cells}</body></html>`, '12\tمرحبا');
    await dragCells(page, [2, 2], [1, 1]);
    await pasteKeys(page);
    expect(await mirrorRows(page)).toEqual([all[0], ['r1c0', '12', 'مرحبا'], all[2]]);

    await putOnClipboard(page, `<p>beside</p>${cells}`, 'beside');
    await clickCell(page, [0, 0]);
    await pasteKeys(page);
    const [first] = await mirrorRows(page);
    expect(first!.slice(1)).toEqual(['r0c1', 'r0c2']);
    expect(first![0]).toContain('beside');
});

test('review mode records the overwritten text; new columns are refused in words', async ({
    context,
}) => {
    const page = await editorPage(context);
    await openTable(page, all);
    await dragCells(page, [0, 0], [0, 1]);
    await copyKeys(page, 'r0c0');
    await setTracking(page, true);
    await clickCell(page, [1, 0]);
    await pasteKeys(page);
    await expect(reviewRows(page).first()).toBeVisible();
    expect((await mirrorRows(page))[1]!.join()).toContain('r0c0');

    const before = await mirrorRows(page);
    await clickCell(page, [2, 2]);
    await press(page, 'Control+v');
    await expect(page.locator('.nge-toast')).toContainText('Track Changes');
    expect(await mirrorRows(page)).toEqual(before);
});

test('a comment on new text in a cell stays when cells are pasted over it (#1134)', async ({
    context,
}) => {
    const page = await editorPage(context);
    await openTable(page, all);
    await dragCells(page, [0, 0], [0, 1]);
    await copyKeys(page, 'r0c0');
    await setTracking(page, true);
    await clickCell(page, [1, 0]);
    await press(page, 'End');
    await page.keyboard.type(' new');
    for (let i = 0; i < 3; i++) await page.keyboard.press('Shift+ArrowLeft');
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    await page.getByPlaceholder('Comment text…').fill('Is this right?');
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
    await expect(page.locator('.nge-cm__card')).toHaveCount(1);

    /* The new text really goes, the old one is marked as deleted. */
    await clickCell(page, [1, 0]);
    await pasteKeys(page);
    expect((await mirrorRows(page))[1]!.slice(0, 2)).toEqual(['r1c0r0c0', 'r1c1r0c1']);
    await expect(page.locator('.nge-cm__card')).toHaveCount(1);
    const xml = await savedXml(page);
    for (const part of ['commentRangeStart', 'commentRangeEnd', 'commentReference']) {
        expect(count(xml, `<w:${part} `)).toBe(1);
    }
});
