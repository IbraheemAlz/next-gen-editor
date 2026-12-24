import { expect, test, type Page } from '@playwright/test';
import { documentText, ENGINE_START, settle } from './helpers/editor';

/* Issue #1272 - `EditorSurface`, the surface of a host that embeds the SDK
 * without our shell (`src/harness/surface-host.tsx`). After a crash it kept the
 * dead canvas, and a start that failed was an unhandled rejection. */

const canvas = (page: Page, generation: number) =>
    page.locator(`canvas[data-canvas-gen="${generation}"]`);
const again = (page: Page) => page.getByRole('button', { name: 'Start the editor again' });

const started = (page: Page) =>
    page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: ENGINE_START,
    });

const write = (page: Page, text: string) =>
    page.evaluate(async (text) => {
        const reply = await (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text });
        if (reply.type === 'ERROR') throw new Error(reply.message);
    }, text);

const ink = (page: Page) =>
    page.evaluate(async () => (await (window as any).__engineClient.probePageInk())[0] as number);

const crash = (page: Page) =>
    page.evaluate(() => {
        (window as any).__paintIdle = false;
        (window as any).__engineClient.forceTrap();
    });

test('after a crash the document is back, on a fresh canvas', async ({ page }) => {
    await page.goto('/?test=editor-surface');
    await started(page);
    await write(page, 'Kept through two crashes. ');
    await settle(page);
    const before = await ink(page);
    expect(before).toBeGreaterThan(50);

    for (const generation of [1, 2]) {
        await crash(page);
        await started(page);
        await expect(canvas(page, generation)).toHaveCount(1);
        await expect(page.locator('canvas')).toHaveCount(1);
        await settle(page);
        expect(await ink(page), 'the page shows it').toBe(before);
        expect(await documentText(page)).toContain('Kept through two crashes.');
    }
});

for (const [what, url] of [
    ['worker', '**/*engine.worker*'],
    ['engine', '**/*.wasm*'],
] as const) {
    test(`the ${what} does not come: the host is told, and can try again`, async ({ page }) => {
        const rejected: string[] = [];
        page.on('pageerror', (error) => rejected.push(error.message));
        await page.route(url, (route) => route.abort());
        await page.goto('/?test=editor-surface');
        await again(page).click({ timeout: ENGINE_START });
        /* Still not there. */
        await expect(canvas(page, 1)).toHaveCount(1);
        await expect(again(page)).toBeVisible();

        await page.unroute(url);
        await again(page).click();
        await started(page);
        await expect(again(page)).toHaveCount(0);
        await write(page, 'At last. ');
        await settle(page);
        expect(await documentText(page)).toContain('At last.');

        /* The same after a crash, where there is a document to keep. */
        await page.route(url, (route) => route.abort());
        await crash(page);
        await expect(again(page)).toBeVisible();
        await page.unroute(url);
        await again(page).click();
        await started(page);
        await settle(page);
        expect(await documentText(page)).toContain('At last.');
        expect(rejected).toEqual([]);
    });
}
