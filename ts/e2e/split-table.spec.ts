import { expect, test, type Page } from '@playwright/test';
import { oneStep } from './helpers/arabic';
import { clickCell, INPUT, labels, openTable, tableMenu } from './helpers/cells';
import { readZipEntry } from './helpers/docx';
import { boot, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { setTracking } from './helpers/review';

/* Issue #1356: Table layout > Split Table, and Ctrl+Shift+Enter in a table.
 * Real clicks and keys; the evidence is the file File > Save writes. */

/** The blocks of the saved document: a paragraph's text, a table's first cells. */
async function blocks(page: Page): Promise<string[]> {
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    const text = (piece: string): string =>
        [...piece.matchAll(/<w:t(?: [^>]*)?>([^<]*)</g)].map((m) => m[1]).join('');
    const body = xml.slice(xml.indexOf('<w:body>') + 8);
    return [...body.matchAll(/<w:tbl>.*?<\/w:tbl>|<w:p[ >].*?<\/w:p>|<w:p\/>/gs)].map(([block]) =>
        block.startsWith('<w:tbl>')
            ? `[${[...block.matchAll(/<w:tr[ >].*?<\/w:tc>/gs)].map(([row]) => text(row)).join(' ')}]`
            : text(block),
    );
}

async function open(page: Page): Promise<void> {
    await boot(page);
    await openTable(page, labels(5, 2));
}

test('Split Table puts the rows from the caret on into a table of their own', async ({ page }) => {
    await open(page);
    await clickCell(page, [2, 1]);
    await oneStep(page, async () => {
        await (await tableMenu(page, 'Table layout', 'Split Table')).click();
        await settle(page);
    });
    /* The keyboard is in the line between. */
    await page.keyboard.type('between');
    expect(await blocks(page)).toEqual([
        'before',
        '[r0c0 r1c0]',
        'between',
        '[r2c0 r3c0 r4c0]',
        'after',
    ]);
});

test('Ctrl+Shift+Enter does it from the keyboard, and in the first row makes a line above', async ({
    page,
}) => {
    await open(page);
    await clickCell(page, [3, 0]);
    await oneStep(page, async () => {
        await page.keyboard.press('Control+Shift+Enter');
        await settle(page);
    });
    expect(await blocks(page)).toEqual(['before', '[r0c0 r1c0 r2c0]', '', '[r3c0 r4c0]', 'after']);
    await clickCell(page, [0, 0]);
    await page.keyboard.press('Control+Shift+Enter');
    await page.keyboard.type('above');
    expect(await blocks(page)).toEqual([
        'before',
        'above',
        '[r0c0 r1c0 r2c0]',
        '',
        '[r3c0 r4c0]',
        'after',
    ]);
});

test('with Track Changes on it is closed and says why', async ({ page }) => {
    await open(page);
    await setTracking(page, true);
    await clickCell(page, [2, 0]);
    const item = await tableMenu(page, 'Table layout', 'Split Table');
    await expect(item).toBeDisabled();
    await expect(item).toHaveAttribute('title', /Track Changes/);
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Shift+Enter');
    await settle(page);
    expect(await blocks(page)).toEqual(['before', '[r0c0 r1c0 r2c0 r3c0 r4c0]', 'after']);
});
