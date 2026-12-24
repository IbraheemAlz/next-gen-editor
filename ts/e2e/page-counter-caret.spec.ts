import { test, expect, type Page } from '@playwright/test';
import { boot, settle, viewAtRest } from './helpers/editor';
import { newDocument } from './helpers/files';
import { firePaste } from './helpers/clipboard';

/* Issue #850 - "Page 2 of 2" in the status bar is the page one writes on. Two
 * pages are in the window whenever a new one begins, and the end of the page
 * above fills more of it for a while: the counter went on naming that one,
 * while the letters appeared on the page below. */

const counter = (page: Page) => page.getByRole('button', { name: /Go to page$/ });

/** How much of the card of page `index` (0-based) the window shows, in px. */
const shows = (page: Page, index: number): Promise<number> =>
    page.evaluate((index) => {
        const view = document.querySelector('.editor-viewport')!.getBoundingClientRect();
        const card = document.querySelectorAll('.editor-page')[index]!.getBoundingClientRect();
        return Math.min(card.bottom, view.bottom) - Math.max(card.top, view.top);
    }, index);

const wheel = async (page: Page, dy: number): Promise<void> => {
    await page.mouse.wheel(0, dy);
    await viewAtRest(page);
};

test('the counter names the page the caret stands on, and the page in view once one has scrolled away', async ({
    page,
}) => {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('The end of the first page');
    await page.keyboard.press('ControlOrMeta+Enter');
    await page.keyboard.type('Annex A');
    await viewAtRest(page);
    expect(await shows(page, 0), 'page 1 shows more of itself').toBeGreaterThan(
        await shows(page, 1),
    );
    await expect(counter(page)).toHaveText('Page 2 of 2');

    /* Up, until the caret's line has left the window: the page one looks at. */
    await page.mouse.move(400, 400);
    await wheel(page, -600);
    await expect(page.locator('.caret')).not.toBeInViewport();
    await expect(counter(page)).toHaveText('Page 1 of 2');

    /* The next letter brings the caret back into view, and the number. */
    await page.keyboard.type('!');
    await viewAtRest(page);
    await expect(counter(page)).toHaveText('Page 2 of 2');
});

test('a paste that ends on the next page names that page', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    const lines = Array.from({ length: 45 }, (_, i) => `Line ${i + 1}`);
    await firePaste(page, { 'text/plain': lines.join('\n') });
    await settle(page);
    await viewAtRest(page);
    const last = page.locator('.editor-page').last().locator('.caret');
    await expect(last).toBeInViewport();
    const pages = await page.locator('.editor-page').count();
    expect(pages).toBeGreaterThan(1);
    await expect(counter(page)).toHaveText(`Page ${pages} of ${pages}`);

    /* A click on the page above, where its text ends. */
    const view = (await page.locator('.editor-viewport').boundingBox())!;
    await page.mouse.move(view.x + view.width / 2, view.y + view.height / 2);
    await wheel(page, -300);
    const above = (await page.locator('.editor-page').nth(pages - 2).boundingBox())!;
    const bottom = Math.min(above.y + above.height, view.y + view.height);
    await page.mouse.click(above.x + above.width / 2, bottom - 120);
    await settle(page);
    await expect(page.locator('.editor-page').nth(pages - 2).locator('.caret')).toBeInViewport();
    await expect(counter(page)).toHaveText(`Page ${pages - 1} of ${pages}`);
});
