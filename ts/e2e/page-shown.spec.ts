/* Issue #1458 - a browser that starts cold may paint the first page and never show
 * it. That takes a computer that has just been started (`first-paint` in `ci.yml`
 * starts one); here the page is only told that it sees nothing. */
import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';

interface Told {
    /** How often the page asked for its canvases to be painted on new stores. */
    __asked: number;
}

/** The page's looks at its canvas find nothing until it has asked `blind` times. */
const blindFor = (page: Page, blind: number): Promise<unknown> =>
    page.addInitScript((until) => {
        const told = window as unknown as Told;
        told.__asked = 0;
        const read = CanvasRenderingContext2D.prototype.getImageData;
        CanvasRenderingContext2D.prototype.getImageData = function (
            ...where: Parameters<typeof read>
        ) {
            const got = read.apply(this, where);
            if (this.canvas.width === 1 && told.__asked < until) got.data.fill(0);
            return got;
        };
        const post = Worker.prototype.postMessage;
        Worker.prototype.postMessage = function (this: Worker, ...sent: [unknown, never]) {
            if ((sent[0] as { type?: string } | undefined)?.type === 'RESHOW_PAGES') told.__asked++;
            post.apply(this, sent);
        };
    }, blind);

const asked = (page: Page): Promise<number> =>
    page.evaluate(() => (window as unknown as Told).__asked);

/** Letters on the first page, counted in pixels by the worker. */
const ink = (page: Page): Promise<number> =>
    page.evaluate(async () => (await (window as any).__engineClient.probePageInk())[0]);

test('a page the browser does not show is painted on a new store (#1458)', async ({ page }) => {
    await blindFor(page, 2);
    await boot(page);
    await expect.poll(() => asked(page)).toBe(2);
    const before = await ink(page);
    expect(before).toBeGreaterThan(500);
    await page.keyboard.type('more');
    await expect.poll(() => ink(page)).toBeGreaterThan(before);
    /* It sees the paper now, and leaves the canvases alone. */
    await page.waitForTimeout(1_500);
    expect(await asked(page)).toBe(2);
});

test('a page that shows is painted once', async ({ page }) => {
    await blindFor(page, 0);
    await boot(page);
    await page.waitForTimeout(700);
    expect(await asked(page)).toBe(0);
    expect(await ink(page)).toBeGreaterThan(500);
});
