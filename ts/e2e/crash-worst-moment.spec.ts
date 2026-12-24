import { test, expect, type BrowserContext, type Page } from '@playwright/test';
import { boot, burst, documentText, openTab, settle } from './helpers/editor';
import { failWrites, snapshotted } from './helpers/event-log';
import { images, insertPng, waitForImages } from './helpers/images';

/* Issue #98 - the worst moment for a crash: a picture, a table of a thousand rows
 * and typing, all of it done and none of it stored yet, in two tabs at once. */

const ROWS = 1000;

/** One tab with work in it that only this page knows of. */
async function tabAtWork(context: BrowserContext, name: string): Promise<Page> {
    const page = await context.newPage();
    await boot(page);
    await snapshotted(page);
    await failWrites(page, ['commands', 'snapshots']);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(`${name} `);
    await insertPng(page, '#20b040');
    await waitForImages(page, 1);
    await page.keyboard.press('ArrowRight');

    await openTab(page, 'Insert');
    await page.getByRole('button', { name: 'Insert table' }).click();
    await page.getByRole('menuitem', { name: 'Insert Table...' }).click();
    const dialog = page.getByRole('dialog', { name: 'Insert Table' });
    await dialog.getByLabel('Columns').fill('2');
    await dialog.getByLabel('Rows').fill(String(ROWS));
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await settle(page);
    return page;
}

test('two tabs with a picture, a table of 1,000 rows and typing crash at once', async ({
    context,
}) => {
    test.setTimeout(150_000);
    const names = ['Left', 'Right'];
    const tabs: Page[] = [];
    for (const name of names) tabs.push(await tabAtWork(context, name));

    await Promise.all(
        tabs.map(async (page) => {
            await page.evaluate(async () => {
                (window as any).__recovered = false;
                await (window as any).__engineClient.armTrap(3, { inside: true });
            });
            await burst(page, [...'uvwxyz']);
            await page.waitForFunction(() => (window as any).__recovered === true);
        }),
    );

    for (const [i, page] of tabs.entries()) {
        const report = await page.evaluate(() => (window as any).__engineClient.lastRecovery);
        expect(report).toMatchObject({ lostCommands: 1, journalGap: 0, tailDropped: false });
        expect(await images(page)).toHaveLength(1);
        const [line, ...table] = (await documentText(page)).split('\n');
        expect(line).toBe(`${names[i]} `);
        expect(table, 'the rows, and the paragraph behind them').toHaveLength(ROWS + 1);
        /* The trap counts what the view sends too (`SET_VIEWPORT`): which letter
           it dies in depends on what was still on its way. */
        const left = table[0]!.trimEnd();
        expect(left, 'the others are in their order').toBe(
            [...'uvwxyz'].filter((letter) => left.includes(letter)).join(''),
        );
        expect(left.length, 'only the letter it died in is lost').toBeGreaterThanOrEqual(5);
        await expect(page.locator('[data-kind="previous-session"]')).toHaveCount(0);
    }
});
