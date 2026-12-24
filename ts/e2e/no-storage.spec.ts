import { test, expect } from '@playwright/test';
import { boot, burst, documentText, settle } from './helpers/editor';
import { beforeWorker, hurryWorker } from './helpers/event-log';

/* Issue #98 - a browser that keeps nothing (site data blocked, some private
 * windows) or has a full disk. The editor did not even start there: its first act
 * was to open the event log, and "could not be loaded" was all one saw. Now it works
 * without a log, says so, and after a crash the page itself has what was typed. */

test('without storage the editor works, says so, and a crash costs one key', async ({ page }) => {
    test.setTimeout(90_000);
    const blocked = `Object.defineProperty(globalThis, 'indexedDB', {
        get() { throw new DOMException('blocked for this test', 'SecurityError'); },
    });`;
    await page.addInitScript(blocked);
    await beforeWorker(page, blocked);
    await boot(page);
    /* It tries a few times before it says so: not in seconds, but at once. */
    const clock = await hurryWorker(page);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Kept: ');
    await expect(page.locator('.nge-recovery-banner')).toContainText(
        'Your edits are not being recorded',
    );
    await clock.stop();

    /* The page is all there is, so it has to last for the next crash, too. */
    let text = 'Kept: ';
    for (const keys of ['abc', 'def']) {
        await settle(page);
        await page.evaluate(() => {
            (window as any).__recovered = false;
            return (window as any).__engineClient.armTrap(2, { inside: true });
        });
        await burst(page, [...keys]);
        await page.waitForFunction(() => (window as any).__recovered === true);
        text += keys[0]! + keys[2]!;
        expect(await documentText(page), 'the key it died in is lost').toBe(text);
        await expect(page.locator('[data-kind="change-lost"]')).toContainText(
            'Your last change was lost',
        );
        await page.keyboard.press('ArrowRight');
    }
});
