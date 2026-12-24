import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issue #233 - the renderer a session starts with, in a browser that offers
 * WebGPU (most Windows and Mac computers do; here Chrome's own software
 * adapter). The GPU renderer draws the first page of a document and no
 * pictures, so a machine that merely has a GPU showed page 2 onwards empty.
 * Headless Chrome composites no canvas: the evidence is the worker-side ink
 * probe. */
test.use({
    launchOptions: { args: ['--enable-unsafe-webgpu', '--use-webgpu-adapter=swiftshader'] },
});

const renderer = (page: Page): Promise<string> =>
    page.evaluate(() => (window as any).__engineClient.renderer as string);
const ink = (page: Page): Promise<Record<number, number>> =>
    page.evaluate(() => (window as any).__engineClient.probePageInk());

test('a browser that offers WebGPU still gets every page drawn (#233)', async ({ page }) => {
    await boot(page);
    const offered = await page.evaluate(
        async () => !!(await (navigator as any).gpu?.requestAdapter()),
    );
    test.skip(!offered, 'this Chrome has no WebGPU adapter, not even in software');

    expect(await renderer(page)).toBe('canvas2d');
    await page.keyboard.type('Page one');
    for (const n of ['two', 'three']) {
        await page.keyboard.press('Control+Enter');
        await page.keyboard.type(`Page ${n}`);
    }
    await settle(page);
    await expect
        .poll(async () => Object.values(await ink(page)).map((n) => n > 50))
        .toEqual([true, true, true]);
});
