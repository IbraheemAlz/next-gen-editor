import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { crash } from './helpers/event-log';

/* Issues #444, #331, #271 - the renderer somebody chose in Settings: it is the next
 * page's, too, and where it cannot draw the editor says why.
 *
 * `?mockBackend=vello` (dev hooks only): an engine that is asked for the GPU
 * renderer REPORTS it and paints with Canvas2D. It also stands in for the choice
 * until somebody makes one. */

const MOCKED = '/?mockBackend=vello';
const renderer = (page: Page) => page.evaluate(() => (window as any).__renderer as string);
const banner = (page: Page) => page.locator('.nge-recovery-banner');

async function ready(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__paintIdle === true);
}

/** Does something that starts the engine again, and waits until it is up. */
async function restarts(page: Page, act: () => Promise<void>): Promise<void> {
    await page.evaluate(() => ((window as any).__recovered = false));
    await act();
    await page.waitForFunction(() => (window as any).__recovered === true);
}

async function choose(page: Page, name: 'Vello' | 'Canvas2D'): Promise<void> {
    await page.getByRole('button', { name: 'Settings' }).click();
    await restarts(page, () =>
        page.getByRole('menuitem', { name: `Switch to ${name}…` }).click(),
    );
    await page.keyboard.press('Escape');
}

test('the renderer chosen in Settings is the next page’s, too', async ({ page }) => {
    await page.goto(MOCKED);
    await ready(page);
    expect(await renderer(page)).toBe('vello');
    await choose(page, 'Canvas2D');
    expect(await renderer(page)).toBe('canvas2d');

    await page.reload();
    await ready(page);
    expect(await renderer(page)).toBe('canvas2d');
    await page.keyboard.press('Control+Shift+D');
    await expect(page.locator('.nge-hud__chosen')).toHaveText('canvas2d');
    await page.keyboard.press('Control+Shift+D');

    await choose(page, 'Vello');
    expect(await renderer(page)).toBe('vello');
    await page.reload();
    await ready(page);
    expect(await renderer(page)).toBe('vello');
    await expect(banner(page), 'what was chosen draws: no news').toHaveCount(0);
});

test('a page that starts without the chosen renderer says why, and Retry keeps the text', async ({
    page,
}) => {
    await page.goto(MOCKED);
    await ready(page);
    await crash(page);
    await crash(page);
    await expect(banner(page)).toContainText('failed 2 times in a row');

    await page.reload();
    await ready(page);
    expect(await renderer(page)).toBe('canvas2d');
    await expect(banner(page)).toHaveAttribute('data-kinds', 'renderer-downgrade');
    await expect(banner(page)).toContainText('Running on the compatibility renderer');
    await expect(banner(page)).toContainText('had failed 2 times in a row');

    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('still here');
    await settle(page);
    await restarts(page, () => banner(page).getByRole('button', { name: 'Retry' }).click());
    expect(await renderer(page)).toBe('vello');
    expect(await documentText(page)).toBe('still here');
    await expect(banner(page)).toHaveCount(0);
});

test('no graphics adapter: whoever asks for the GPU renderer is told', async ({ page }) => {
    /* Whatever this machine has: the worker's browser offers no WebGPU. */
    await page.route('**/*engine.worker*', async (route) => {
        const response = await route.fetch();
        const noGpu = `Object.defineProperty(navigator, 'gpu', { value: undefined });`;
        await route.fulfill({ response, body: `${noGpu}\n${await response.text()}` });
    });
    await boot(page);
    await expect(banner(page)).toHaveCount(0);
    await choose(page, 'Vello');
    expect(await renderer(page)).toBe('canvas2d');
    await expect(banner(page)).toHaveAttribute('data-kinds', 'renderer-unavailable');
    await expect(banner(page)).toContainText('no graphics adapter');

    /* The next start tries it again, without a word. */
    await page.reload();
    await ready(page);
    await page.keyboard.press('Control+Shift+D');
    await expect(page.locator('.nge-hud__chosen')).toHaveText('vello (no graphics adapter)');
    await expect(banner(page)).toHaveCount(0);
});

test('with the browser’s storage blocked, quick reloads are no crashes (#271)', async ({ page }) => {
    await page.addInitScript(() => {
        Object.defineProperty(window, 'localStorage', {
            get() {
                throw new DOMException('blocked for this test', 'SecurityError');
            },
        });
    });
    await page.goto(MOCKED);
    for (let reloads = 0; reloads < 3; reloads++) {
        await ready(page);
        expect(await renderer(page), `after ${reloads} reloads`).toBe('vello');
        await page.reload();
    }
    await ready(page);
    expect(await renderer(page)).toBe('vello');
    await page.keyboard.press('Control+Shift+D');
    await expect(page.locator('.nge-hud__exits')).toHaveText('counted in this page only');

    /* The crashes of this page still count. */
    await crash(page);
    await crash(page);
    expect(await renderer(page)).toBe('canvas2d');
});
