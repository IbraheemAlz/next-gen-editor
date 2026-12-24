import { test, expect, type Page } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './helpers/editor';
import { holdReplies, heldSent, releaseReplies } from './helpers/print';
import { openFile } from './helpers/files';
import { expectNoMessage, toast } from './helpers/messages';

/* Issue #850 (second half) - the status bar's "Page 3 of 12" opens a small
 * box: Enter puts the caret on that page's first line and shows the page, also
 * for a page the lazy layout has not reached; what is no page is refused in
 * the box and moves nothing. */

const PERF_50P = fileURLToPath(new URL('../../tests/perf/50p.docx', import.meta.url));

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const counter = (page: Page) => page.getByRole('button', { name: /Go to page$/ });
const box = (page: Page) => page.getByRole('dialog', { name: 'Go to page' });
const pageField = (page: Page) => box(page).getByRole('textbox', { name: 'Page' });
const message = (page: Page) => box(page).locator('.nge-page-box__message');

async function openLong(page: Page): Promise<void> {
    await boot(page);
    await openFile(page, PERF_50P);
    await settle(page);
    /* Only the top is laid out. */
    await expect(counter(page)).toHaveText(/^Page 1 of \d+\+$/);
}

const laidOut = async (page: Page): Promise<number> =>
    Number(/of (\d+)/.exec(await counter(page).innerText())![1]);

test('Enter goes to a page that is not laid out yet; typing goes to its first line', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLong(page);
    expect(await laidOut(page)).toBeLessThan(40);

    await counter(page).click();
    await expect(pageField(page)).toBeFocused();
    await expect(pageField(page)).toHaveValue('1');
    /* The number is selected: typing replaces it. */
    await page.keyboard.type('40');
    await page.keyboard.press('Enter');

    await expect(box(page)).toBeHidden({ timeout: 30_000 });
    await expect(input(page)).toBeFocused();
    await expect(counter(page)).toHaveText(/^Page 40 of \d+/);

    /* The caret stands on the page's first line, in view. */
    const card = page.locator('.editor-page').nth(39);
    const caret = card.locator('.caret');
    await expect(caret).toBeInViewport();
    const top = async () => {
        const [c, p] = [await caret.boundingBox(), await card.boundingBox()];
        return c && p ? (c.y - p.y) / p.height : Number.NaN;
    };
    const line = await top();
    expect(line, 'the first line under the top margin').toBeGreaterThan(0.03);
    expect(line).toBeLessThan(0.13);
    await page.keyboard.type('Here ');
    await settle(page);
    expect(await top(), 'typed text is on that line').toBeCloseTo(line, 3);
    await page.keyboard.press('ControlOrMeta+z');

    /* The line above is on the page before. */
    await page.keyboard.press('ArrowUp');
    await settle(page);
    await expect(page.locator('.editor-page').nth(38).locator('.caret')).toHaveCount(1);
});

test('what is no page is refused in the box and moves nothing', async ({ page }) => {
    test.setTimeout(60_000);
    await openLong(page);
    await counter(page).click();
    for (const [typed, answer] of [
        ['abc', 'Type the page as a number, for example 3.'],
        ['0', 'Page numbers start at 1.'],
        ['', 'Type a page number.'],
    ] as const) {
        await pageField(page).fill(typed);
        await page.keyboard.press('Enter');
        await expect(message(page)).toHaveText(answer);
        await expect(pageField(page)).toHaveValue(typed);
    }
    /* Past the end: only the engine knows, once it has laid out everything. */
    await pageField(page).fill('9999');
    await page.keyboard.press('Enter');
    await expect(message(page)).toHaveText(/^This document has \d+ pages\.$/, { timeout: 30_000 });
    await expect(pageField(page)).toBeFocused();
    await expectNoMessage(toast(page));

    /* Escape gives the document back, with the caret where it was. */
    await page.keyboard.press('Escape');
    await expect(box(page)).toBeHidden();
    await expect(input(page)).toBeFocused();
    await settle(page);
    await expect(page.locator('.editor-page').first().locator('.caret')).toHaveCount(1);
    await expect(counter(page)).toHaveText(/^Page 1 of \d+$/);
});

test('an answer from the engine never touches a number the user is typing', async ({ page }) => {
    test.setTimeout(60_000);
    await openLong(page);
    await holdReplies(page, 'GO_TO_PAGE');
    await counter(page).click();
    await page.keyboard.type('3');
    await page.keyboard.press('Enter');
    await expect.poll(() => heldSent(page)).toBe(1);
    await pageField(page).fill('12');
    await releaseReplies(page);
    await settle(page);
    await expect(box(page), 'the box stays for the new number').toBeVisible();
    await expect(pageField(page)).toHaveValue('12');
    await page.keyboard.press('Enter');
    await expect(box(page)).toBeHidden({ timeout: 30_000 });
    await expect(counter(page)).toHaveText(/^Page 12 of /);
});
