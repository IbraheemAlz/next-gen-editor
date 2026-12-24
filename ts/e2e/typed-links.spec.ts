/* Issue #893 — a typed web or mail address becomes a link when a space, Enter
 * or a sign behind it ends it, and one Ctrl+Z gives the plain text back. */
import { test, expect, type Page } from '@playwright/test';
import { count, savedXml } from './helpers/clipboard';
import { boot, burst, documentText, settle } from './helpers/editor';

const hidden = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

/** An empty document with the caret in it. */
async function empty(page: Page): Promise<void> {
    await boot(page);
    await hidden(page).focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    await expect.poll(() => documentText(page)).toBe('');
}

const links = async (page: Page): Promise<number> => count(await savedXml(page), '<w:hyperlink ');

test('typed addresses become links, each taken back by one Ctrl+Z', async ({ page }) => {
    await empty(page);
    await page.keyboard.type('See https://example.com/a. Mail me@example.com');
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await links(page)).toBe(2);

    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await links(page)).toBe(1);
    expect(await documentText(page)).toBe('See https://example.com/a. Mail me@example.com\n');

    /* Typing goes on as text, and the link that was taken back stays away.
       (Reading the text selected it all.) */
    await page.keyboard.press('Control+End');
    await page.keyboard.type('or call');
    await settle(page);
    expect(await links(page)).toBe(1);
    expect(await documentText(page)).toContain('\nor call');
});

test('an address typed faster than the engine answers is a link all the same', async ({ page }) => {
    await empty(page);
    await burst(page, [...'to www.example.com', ' ', ...'now', 'ENTER', ...'x@y']);
    await settle(page);
    expect(await documentText(page)).toBe('to www.example.com now\nx@y');
    expect(await links(page)).toBe(1);
});
