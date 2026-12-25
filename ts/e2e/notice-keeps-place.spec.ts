import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issue #1494 - a notice that comes in above the page, and goes again, leaves
 * the text where it is on the screen: a click on its way to a word finds it. */

test.use({ viewport: { width: 1280, height: 900 } });

const viewport = (page: Page) => page.locator('.editor-viewport');
const notice = (page: Page) => page.locator('.nge-recovery-banner [data-kind="missing-font"]');
const scrolledTo = (page: Page) => viewport(page).evaluate((v) => v.scrollTop);

/** Where the paper of page `n` begins in the window. */
const paperAt = (page: Page, n: number) =>
    page
        .locator(`.editor-page[data-page-index="${n}"]`)
        .evaluate((e) => e.getBoundingClientRect().top);

async function longDocument(page: Page): Promise<void> {
    await boot(page);
    const text = Array.from({ length: 200 }, (_, i) => `line number ${i + 1}`).join('\n');
    await page.evaluate(
        (t) =>
            (window as any).__dispatch({
                type: 'OPEN_DOCUMENT',
                bytes: new TextEncoder().encode(t),
                format: 'plain_text',
                name: 'long.txt',
            }),
        text,
    );
    await settle(page);
}

test('a notice that comes in and goes leaves the text in its place', async ({ page }) => {
    await longDocument(page);
    await viewport(page).hover();
    await page.mouse.wheel(0, 1400);
    await expect.poll(() => scrolledTo(page)).toBe(1400);
    await page.locator('.editor-page[data-page-index="1"] canvas').click({ position: { x: 300, y: 500 } });
    await settle(page);

    const before = await paperAt(page, 1);
    const edge = async () => (await viewport(page).boundingBox())!.y;
    const high = await edge();
    await page.keyboard.insertText('\u4e2d');
    await expect(notice(page)).toBeVisible();
    await settle(page);
    expect(await edge()).toBeGreaterThan(high + 20);
    expect(Math.abs((await paperAt(page, 1)) - before)).toBeLessThan(1);

    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(notice(page)).toHaveCount(0);
    await settle(page);
    expect(await edge()).toBe(high);
    expect(Math.abs((await paperAt(page, 1)) - before)).toBeLessThan(1);
    expect(await scrolledTo(page)).toBe(1400);
});

test('at the very top the page begins below the notice', async ({ page }) => {
    await longDocument(page);
    await page.locator('.editor-page canvas').first().click({ position: { x: 300, y: 120 } });
    const [paper, high] = [await paperAt(page, 0), (await viewport(page).boundingBox())!.y];
    await page.keyboard.insertText('\u4e2d');
    await expect(notice(page)).toBeVisible();
    await settle(page);
    const down = (await viewport(page).boundingBox())!.y - high;
    expect(down).toBeGreaterThan(20);
    expect(await scrolledTo(page)).toBe(0);
    expect(Math.abs((await paperAt(page, 0)) - paper - down)).toBeLessThan(1);
});
