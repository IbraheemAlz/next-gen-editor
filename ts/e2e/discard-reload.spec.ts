import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* A document that was discarded is not offered again, however soon the page goes
 * away (issue #443). The offer left the screen at once, but the browser deletes in
 * its own time, on a busy disk in a minute: a reload before that took the deletion
 * with it, and the next start offered the document the user had given up. */

const offer = (page: Page) => page.locator('[data-kind="previous-session"]');

async function typed(page: Page, text: string): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.type(text);
    await settle(page);
}

async function started(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__paintIdle === true);
}

/** A page that starts with the offer of a document somebody typed `text` in. */
async function offered(page: Page, text: string): Promise<void> {
    await boot(page);
    page.on('dialog', (d) => void d.accept());
    await typed(page, text);
    await page.reload();
    await started(page);
    await expect(offer(page)).toBeVisible();
}

/** The browser deletes nothing for as long as this page lives: another write to the
 *  archive goes on and on. */
async function busyDisk(page: Page): Promise<void> {
    await page.evaluate(
        () =>
            new Promise<void>((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const store = open.result
                        .transaction('archive', 'readwrite')
                        .objectStore('archive');
                    const goOn = (): void => {
                        store.get('nothing').onsuccess = goOn;
                    };
                    goOn();
                    resolve();
                };
            }),
    );
}

/** The click and the reload in one task: nothing in between. */
async function pressAndReload(page: Page, button: string): Promise<void> {
    await Promise.all([
        page.waitForEvent('load'),
        page.evaluate((button) => {
            const all = document.querySelectorAll<HTMLElement>('.nge-recovery-banner button');
            const named = [...all].find(
                (b) => (b.getAttribute('aria-label') ?? b.textContent ?? '').trim() === button,
            );
            named!.click();
            location.reload();
        }, button),
    ]);
    await started(page);
    await settle(page);
}

test('Discard and a reload at once: the document is not offered again', async ({ page }) => {
    await offered(page, 'given up');
    await busyDisk(page);
    await pressAndReload(page, 'Discard');
    await expect(offer(page)).toHaveCount(0);

    /* It is not only hidden: the start after that finds nothing either way. */
    await expect
        .poll(() => page.evaluate(() => localStorage.getItem('nge.archive-given-up')))
        .toBeNull();
    await page.reload();
    await started(page);
    await settle(page);
    await expect(offer(page)).toHaveCount(0);
});

test('Dismiss on a document that was saved as a download, and a reload at once', async ({
    page,
}) => {
    await boot(page);
    await typed(page, 'saved as a download');
    const download = page.waitForEvent('download');
    await page.keyboard.press('ControlOrMeta+s');
    await download;
    await expect
        .poll(() => page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges))
        .toBe(false);
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Close/ }).click();
    await expect(offer(page)).toContainText('was saved as a download');
    await busyDisk(page);
    /* It is offered once: to dismiss it is to give it up (#1022). */
    await pressAndReload(page, 'Dismiss recovery notice');
    await expect(offer(page)).toHaveCount(0);
});

test('an offer that was only dismissed is there again after the reload', async ({ page }) => {
    await offered(page, 'undecided');
    await pressAndReload(page, 'Dismiss recovery notice');
    await expect(offer(page)).toBeVisible();
});
