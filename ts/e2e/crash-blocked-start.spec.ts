import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText } from './helpers/editor';
import { failWrites, snapshotted } from './helpers/event-log';

/* Issues #98 and #1135 together - the engine dies in the middle of fast typing, and
 * the files of the next one do not come (the editor was published anew since this
 * page was opened, the network is gone). The browser has stored nothing of what was
 * typed. Whichever way the user goes on, it is there. */

const ENGINE = '**/*.wasm*';
const LETTERS = 'acdefghijklmnopqrstuvwxyz0123456789'; // 'B' is Bold to `burst`.

const failed = (page: Page) => page.locator('.boot-overlay--failed');

/** The engine dies in the 20th letter, and there is no other one to be had. */
async function dieForGood(page: Page): Promise<void> {
    await boot(page);
    await snapshotted(page);
    await failWrites(page, ['commands', 'snapshots']);
    await page.route(ENGINE, (route) => route.abort());
    await page.evaluate(async () => {
        const w = window as any;
        w.__paintIdle = false;
        await w.__engineClient.armTrap(20, { inside: true });
    });
    await burst(page, [...LETTERS]);
    await expect(failed(page)).toContainText('Your document is kept.');
}

/** The next start gets its files. */
async function started(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 30_000,
    });
    await expect(page.locator('.boot-overlay')).toHaveCount(0);
}

test('"Try again" brings back every letter but the one the engine died in', async ({ page }) => {
    await dieForGood(page);
    /* As often as it takes. */
    await failed(page).getByRole('button', { name: 'Try again' }).click();
    await expect(failed(page)).toHaveCount(0);
    await expect(failed(page)).toHaveCount(1);
    await page.unroute(ENGINE);
    await failed(page).getByRole('button', { name: 'Try again' }).click();
    await started(page);
    const typed = LETTERS.slice(0, 19) + LETTERS.slice(20);
    expect((await documentText(page)).split('Hello')[0]).toBe(typed);
    await expect(page.locator('.nge-recovery-banner')).toContainText('Your last change was lost');
});

/* Issues #1273 and #1370 - what the dead engine had not come to goes along. */
test('the page is loaded anew: the document it offers has every letter but that one, too', async ({
    page,
}) => {
    page.on('dialog', (d) => void d.accept());
    await dieForGood(page);
    await page.unroute(ENGINE);
    await page.reload();
    await started(page);
    await page.evaluate(() => void ((window as any).__recovered = false));
    await page.getByRole('button', { name: 'Recover', exact: true }).click();
    await page.waitForFunction(() => (window as any).__recovered === true);
    const typed = LETTERS.slice(0, 19) + LETTERS.slice(20);
    expect((await documentText(page)).split('Hello')[0]).toBe(typed);
    await expect(page.locator('.nge-recovery-banner')).toContainText('Your last change was lost');
});
