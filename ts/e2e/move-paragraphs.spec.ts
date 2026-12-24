import { expect, test, type Page } from '@playwright/test';
import { blank, keys, oneStep, spoken, times, type } from './helpers/arabic';
import { clickCell, labels, openTable } from './helpers/cells';
import { readZipEntry } from './helpers/docx';
import { boot, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { shownMarkers } from './helpers/lists';
import { expectNoMessage, toast } from './helpers/messages';
import { decideAll, setTracking } from './helpers/review';

/* Issue #1240: Alt+Shift+Up and Down move the paragraph, the selected ones, or
 * the table row, past what stands beside it. Real keys only. */

const UP = 'Alt+Shift+ArrowUp';
const DOWN = 'Alt+Shift+ArrowDown';

const lines = async (page: Page) => (await spoken(page)).map((line) => line.replace(/^\w+: /, ''));

test('the line of the caret goes up and down, and the caret stays in it', async ({ page }) => {
    await blank(page);
    await type(page, 'one\ntwo\nthree');
    await keys(page, 'ArrowUp', 'Home', 'ArrowRight');
    await oneStep(page, () => keys(page, UP));
    expect(await lines(page)).toEqual(['two', 'one', 'three']);
    /* The first line stays, and the letter goes where the caret was. */
    await keys(page, UP);
    await type(page, 'X');
    expect(await lines(page)).toEqual(['tXwo', 'one', 'three']);
    await keys(page, DOWN, DOWN, DOWN);
    await type(page, 'Y');
    expect(await lines(page)).toEqual(['one', 'three', 'tXYwo']);
    await expectNoMessage(toast(page));

    await keys(page, 'F1');
    const row = page.getByRole('dialog').getByRole('row').filter({ hasText: 'Move the paragraph up' });
    await expect(row.locator('kbd')).toHaveText('Alt+Shift+↑');
    await page.keyboard.press('Escape');
});

test('selected items of a list go together, stay selected, and the list counts on', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'a\nbb\ncc\nd');
    await keys(page, 'Control+a', 'Control+/');
    await keys(page, 'Control+Home', 'ArrowDown', 'Shift+ArrowDown', 'Shift+End');
    await oneStep(page, () => keys(page, DOWN));
    expect(await shownMarkers(page)).toEqual([
        { text: 'a', marker: '1.' },
        { text: 'd', marker: '2.' },
        { text: 'bb', marker: '3.' },
        { text: 'cc', marker: '4.' },
    ]);
    await times(page, UP, 2);
    expect(await lines(page)).toEqual(['bb', 'cc', 'a', 'd']);
    await type(page, 'x');
    expect(await lines(page), 'both were selected').toEqual(['x', 'a', 'd']);
});

const rows = async (page: Page) => {
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    return [...xml.matchAll(/<w:tr[ >].*?<\/w:tr>/gs)].map(
        (row) => (row[0].match(/<w:(?:t|delText)(?: [^>]*)?>([^<]*)</) ?? [])[1],
    );
};

test('in a table the row goes, and in review mode it is recorded', async ({ page }) => {
    await boot(page);
    await openTable(page, labels(3, 2));
    await clickCell(page, [1, 0]);
    await oneStep(page, () => keys(page, UP));
    expect(await rows(page)).toEqual(['r1c0', 'r0c0', 'r2c0']);
    await keys(page, DOWN);
    expect(await rows(page)).toEqual(['r0c0', 'r1c0', 'r2c0']);

    await setTracking(page, true);
    await clickCell(page, [2, 0]);
    await keys(page, UP, UP);
    await decideAll(page, 'Reject');
    expect(await rows(page)).toEqual(['r0c0', 'r1c0', 'r2c0']);
    await clickCell(page, [2, 0]);
    await keys(page, UP, UP);
    await decideAll(page, 'Accept');
    expect(await rows(page)).toEqual(['r2c0', 'r0c0', 'r1c0']);
});

test('in review mode a paragraph says why it stays', async ({ page }) => {
    await blank(page);
    await type(page, 'one\ntwo');
    await setTracking(page, true);
    await keys(page, UP);
    await expect(toast(page)).toContainText('cannot be tracked yet');
    await settle(page);
    expect(await lines(page)).toEqual(['one', 'two']);
});
