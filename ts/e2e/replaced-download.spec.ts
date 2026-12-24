import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #1022 - in a browser without the File System Access API (this suite's
 * default, `playwright.config.ts`) a save is a download, and the page never
 * learns whether that ended in a file or in "Cancel". When another document
 * takes the place of one that was only saved that way, the old one is offered
 * once more. */

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const question = (page: Page) => page.getByRole('dialog', { name: 'Save your changes?' });
const offer = (page: Page) => page.locator('[data-kind="previous-session"]');

async function fileMenu(page: Page, item: RegExp): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: item }).click();
}

async function typeOver(page: Page, text: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await settle(page);
}

/** File > New, Save: the browser may ask where to, and the user may cancel
 *  that box: the page sees the same either way. */
async function newAndSave(page: Page): Promise<void> {
    const download = page.waitForEvent('download');
    await fileMenu(page, /^New/);
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await (await download).cancel();
    await expect.poll(() => documentText(page)).toBe('');
}

const unsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges as boolean);

test('New, Save, and Cancel in the browser’s box: the document can be had back', async ({ page }) => {
    await boot(page);
    await typeOver(page, 'Worth keeping');
    await newAndSave(page);
    await expect(offer(page)).toContainText('was saved as a download');
    await offer(page).getByRole('button', { name: 'Recover' }).click();
    await expect(page.locator('.a11y-mirror')).toContainText('Worth keeping');
    await expect(offer(page)).toHaveCount(0);
    expect(await unsaved(page), 'it is in no file').toBe(true);
    expect(await documentText(page)).toBe('Worth keeping');

    /* A dismissed offer is over, the next document is a new one. */
    await newAndSave(page);
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(offer(page)).toHaveCount(0);
    await typeOver(page, 'The next one');
    await newAndSave(page);
    await expect(offer(page)).toContainText('was saved as a download');
    /* One replaced document, not a list of them. */
    await expect(offer(page).getByRole('button', { name: 'Recover' })).toHaveCount(1);
    await offer(page).getByRole('button', { name: 'Discard' }).click();
    await expect(offer(page)).toHaveCount(0);
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await expect(offer(page)).toHaveCount(0);
});

test('Ctrl+S, then Close: saved as far as the page knows, so no question, but an offer', async ({
    page,
}) => {
    await boot(page);
    await typeOver(page, 'Saved with a key');
    const download = page.waitForEvent('download');
    await page.keyboard.press('ControlOrMeta+s');
    await download;
    await expect.poll(() => unsaved(page)).toBe(false);
    await fileMenu(page, /^Close/);
    await expect.poll(() => documentText(page)).toBe('');
    await expect(question(page)).toHaveCount(0);
    await expect(offer(page)).toBeVisible();
    /* An offer nobody answered is still there after a reload. */
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await offer(page).getByRole('button', { name: 'Recover' }).click();
    await expect(page.locator('.a11y-mirror')).toContainText('Saved with a key');
});

test('no offer when nothing can be lost: given up, never edited, or still in the window', async ({
    page,
}) => {
    await boot(page);
    await typeOver(page, 'Not worth it');
    await fileMenu(page, /^New/);
    await page.getByRole('button', { name: 'Don’t save' }).click();
    await expect.poll(() => documentText(page)).toBe('');
    await fileMenu(page, /^New/);
    await settle(page);
    await expect(offer(page)).toHaveCount(0);

    /* An open that is refused leaves the document where it is. */
    await typeOver(page, 'Still here');
    const download = page.waitForEvent('download');
    await page.keyboard.press('ControlOrMeta+s');
    await download;
    await expect.poll(() => unsaved(page)).toBe(false);
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'broken.docx',
        mimeType: 'application/octet-stream',
        buffer: Buffer.from('no document'),
    });
    await expect(page.locator('.nge-fm__error')).toBeVisible();
    await settle(page);
    expect(await documentText(page)).toBe('Still here');
    await expect(offer(page)).toHaveCount(0);
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await expect(offer(page)).toHaveCount(0);
});
