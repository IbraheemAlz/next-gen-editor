import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #98 - nobody stops typing because the engine crashed.
 *
 * The next engine needs a second or more. What was typed in that time went to a
 * button of the crash dialog: 30 to 37 letters of somebody typing twelve a second
 * on a busy machine, and nobody said so. Now the keys wait for the next engine.
 *
 * Real keys. The recovery is held back until all of them are pressed. */

test.describe.configure({ timeout: 60_000 });

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

/** Types `One `, and the engine dies in the key that follows it. */
async function typeAndCrash(page: Page): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('One ');
    await settle(page);
    await page.evaluate(async () => {
        const w = window as any;
        const client = w.__engineClient;
        const recover = client.recover.bind(client);
        const engine = new Promise<void>((resolve) => (w.__letTheEngineCome = resolve));
        client.recover = (canvas: OffscreenCanvas) => engine.then(() => recover(canvas));
        w.__recovered = false;
        await client.armTrap(1, { inside: true });
    });
    await page.keyboard.press('x');
    await expect(page.locator('.boot-overlay')).toHaveText(
        'Restoring your document… You can go on typing.',
    );
}

async function engineComes(page: Page): Promise<void> {
    await page.evaluate(() => (window as any).__letTheEngineCome());
    await page.waitForFunction(() => (window as any).__recovered === true);
}

test('what is typed while the engine starts again goes where it belongs', async ({ page }) => {
    await boot(page);
    await typeAndCrash(page);
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('two, three');
    await page.keyboard.press('Enter');
    await page.keyboard.type('fourr');
    await page.keyboard.press('Backspace');
    /* A key that needs the pages, which are not there yet. */
    await page.keyboard.press('Home');
    await page.keyboard.type('and ');
    await page.keyboard.press('End');
    await expect(page.locator('.nge-trap')).toHaveCount(0);

    await engineComes(page);
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('One two, three\nand four!');
    await expect(page.locator('.nge-recovery-banner')).toContainText('Your last change was lost');
});

test('when it takes long the crash dialog comes, and what was typed until then stays', async ({
    page,
}) => {
    await page.clock.install();
    await boot(page);
    await typeAndCrash(page);
    await page.keyboard.type('two');
    await page.clock.fastForward(10_000);
    await expect(page.getByRole('button', { name: 'Reload engine' })).toBeFocused();

    await engineComes(page);
    await expect(page.locator('.nge-trap')).toHaveCount(0);
    await expect(input(page), 'the dialog hands the keyboard back').toBeFocused();
    await page.keyboard.type(' three');
    expect(await documentText(page)).toBe('One two three');
});
