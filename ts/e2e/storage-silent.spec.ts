/* Issue #1128 - the browser's storage says nothing at all: a database that is
 * asked for and never comes, a tab that keeps the rows or a lock to itself. The
 * editor starts all the same, and one types on. */
import { expect, test, type Page } from '@playwright/test';
import { endTrouble, troubleLog } from './helpers/blocked-log';
import { documentText } from './helpers/editor';
import { crash, eventLog, hurryWorker } from './helpers/event-log';

const BAR = '.nge-recovery-banner';

test.setTimeout(150_000);

/** It may take as long as it waits for the storage, but no longer. */
async function start(page: Page): Promise<void> {
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 60_000,
    });
}

async function write(page: Page, text: string): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await expect.poll(() => documentText(page)).toBe(text);
}

/** A page of this site beside the editor, without an editor in it. */
async function neighbour(page: Page): Promise<Page> {
    const other = await page.context().newPage();
    await other.goto('/fonts.json');
    return other;
}

test('a log that never opens: one writes, is told, and it is all there when it opens', async ({
    page,
}) => {
    await troubleLog(page, 'silent', 'everywhere');
    await start(page);
    const clock = await hurryWorker(page);
    await write(page, 'Written all the same.');
    await expect(page.locator(BAR)).toHaveAttribute('data-kinds', 'journal-failing');

    await clock.stop();
    await endTrouble(page);
    await page.keyboard.press('End');
    await page.keyboard.type(' And more.');
    await expect(page.locator(BAR)).toHaveCount(0);
    expect(await eventLog(page)).toMatchObject({ clean: false, gap: [] });
    expect((await crash(page)).logTruncated).toBe(false);
    expect(await documentText(page)).toBe('Written all the same. And more.');
});

test('a log whose rows another tab keeps to itself', async ({ page }) => {
    await troubleLog(page, 'taken', 'everywhere');
    await start(page);
    await hurryWorker(page);
    await write(page, 'Written all the same.');
    await expect(page.locator(BAR)).toHaveAttribute('data-kinds', 'journal-failing');
    /* The page has every row itself. A crash that waits for the log first, as
     * `crash()` does, never comes. */
    await page.evaluate(async () => {
        const w = window as any;
        w.__recovered = false;
        await w.__engineClient.armTrap(1, { inside: true });
        void w.__dispatch({ type: 'PING' }).catch(() => undefined);
    });
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 60_000,
    });
    expect(await documentText(page)).toBe('Written all the same.');
});

test('a tab that never gives the lock of the start back', async ({ page }) => {
    const other = await neighbour(page);
    await other.evaluate(
        () =>
            new Promise<void>((resolve) => {
                void navigator.locks.request('nge-tab-claim', () => {
                    resolve();
                    return new Promise(() => undefined);
                });
            }),
    );
    await start(page);
    await write(page, 'Written all the same.');
});

test('a browser that names neither its databases nor its locks', async ({ page }) => {
    await page.addInitScript(() => {
        const never = () => new Promise<never>(() => undefined);
        IDBFactory.prototype.databases = never;
        LockManager.prototype.query = never;
    });
    await start(page);
    await write(page, 'Written all the same.');
});
