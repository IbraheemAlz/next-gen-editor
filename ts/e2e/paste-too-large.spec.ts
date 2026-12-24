import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #653 - a copy that holds more than one paste may (250,000 paragraphs)
 * was handed to the engine whole. With twice as many the engine ran out of
 * memory and started over. */

const TOO_MANY = 250_001;

/** Ctrl+V with `flavours` on the clipboard, given as a piece and how often. */
async function paste(page: Page, flavours: Record<string, readonly [string, number]>) {
    await page.evaluate((flavours) => {
        const clipboardData = new DataTransfer();
        for (const [type, [piece, times]] of Object.entries(flavours)) {
            clipboardData.setData(type, piece.repeat(times));
        }
        document
            .querySelector('textarea[data-nge-hidden-input]')!
            .dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
    }, flavours);
}

test('of a copy that is too large the text goes in, and else nothing, in words', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.type('before ');
    const said = page.locator('.ui-error-banner[role="alert"]');

    await paste(page, { 'text/html': ['<p>a', TOO_MANY], 'text/plain': ['the text', 1] });
    await expect(said).toContainText('Only the text was pasted');
    await page.keyboard.type(' behind');
    await settle(page);
    expect(await documentText(page)).toBe('before the text behind');

    await page.keyboard.press('Control+End');
    await paste(page, { 'text/html': ['<p>a', TOO_MANY], 'text/plain': ['a\n', TOO_MANY] });
    await expect(said).toContainText('the copy is too large');
    await page.keyboard.type('!');
    await settle(page);
    expect(await documentText(page)).toBe('before the text behind!');
});
