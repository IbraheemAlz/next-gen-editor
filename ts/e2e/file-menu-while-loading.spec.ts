import { test, expect } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { heldSent, holdReplies, releaseReplies } from './helpers/print';

/* Issue #1044 — File > Open closed the menu when the file had loaded: the one
 * the user had opened again meanwhile went away under the pointer. */
test('a File menu opened while a file loads stays open when it has loaded', async ({ page }) => {
    await boot(page);
    const trigger = page.locator('.nge-fm__trigger');
    const menu = page.locator('.nge-fm__menu');
    await trigger.click();
    await expect(menu).toBeVisible();
    await holdReplies(page, 'OPEN_DOCUMENT');
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'long.txt',
        mimeType: 'text/plain',
        buffer: Buffer.from('the file that was opened'),
    });
    await expect(menu, 'choosing the file closes the menu').toHaveCount(0);
    await expect.poll(() => heldSent(page)).toBe(1);

    await trigger.click();
    await expect(menu).toBeVisible();
    await releaseReplies(page);
    await settle(page);
    await expect(menu, 'the menu the user opened').toBeVisible();
    expect(await documentText(page)).toBe('the file that was opened');
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().hover();
    await expect(menu).toBeVisible();
});
