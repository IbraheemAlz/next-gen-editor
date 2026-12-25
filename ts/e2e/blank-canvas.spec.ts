import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';

/* Issue #1390 - the browser can lose the picture of a page and say nothing. The
 * engine leaves out a page whose canvas shows what it painted there last (#497),
 * so such a page was blank until something on it changed: with the first key.
 *
 * `__forceContextLoss(page, 'lost')` is that browser: the canvas is empty, and
 * nobody says that it can be painted again (that is #502, `canvas-context`).
 * The letters are counted in the worker, for a headless Chrome shows no canvas. */

const MIN_INK = 500;

const inkOf = (page: Page): Promise<Record<number, number>> =>
    page.evaluate(() => (window as any).__engineClient.probePageInk());

const empty = (page: Page, idx: number): Promise<string> =>
    page.evaluate((i) => (window as any).__forceContextLoss(i, 'lost'), idx);

test('a page that loses its picture behind the loading screen is there when the screen goes', async ({
    page,
}) => {
    await page.addInitScript(() => {
        let covered = false;
        new MutationObserver((_, watch) => {
            const cover = document.querySelector('.boot-overlay') !== null;
            if (covered && !cover) {
                watch.disconnect();
                /* In front of the frame that comes behind the loading screen. */
                (window as any).__forceContextLoss(0, 'lost').then(() => {
                    (window as any).__emptied = true;
                });
            }
            covered = cover;
        }).observe(document, { childList: true, subtree: true });
    });
    await boot(page);
    expect(await page.evaluate(() => (window as any).__emptied)).toBe(true);
    expect((await inkOf(page))[0]).toBeGreaterThan(MIN_INK);
});

test('whoever comes back to the tab finds every page painted', async ({ page }) => {
    await boot(page);
    const line = 'The quick brown fox jumps over the lazy dog, line by line.\n';
    await page.evaluate(
        (text) => (window as any).__dispatch({ type: 'PASTE_PLAIN', text }),
        line.repeat(120),
    );
    /* The window went with the caret to the end of what was pasted; at the top
     * it holds two pages. */
    await page.keyboard.press('Control+Home');
    const two = async (): Promise<number[]> => {
        const ink = await inkOf(page);
        return [0, 1].map((i) => ink[i] ?? -1);
    };
    await expect.poll(async () => Math.min(...(await two()))).toBeGreaterThan(MIN_INK);
    const before = await two();

    for (const idx of [0, 1]) await empty(page, idx);
    expect(await two()).toEqual([0, 0]);
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await expect.poll(two).toEqual(before);
});
