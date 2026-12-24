import { test, expect } from '@playwright/test';
import { troubleLog } from './helpers/blocked-log';
import { boot, burst, documentText, settle } from './helpers/editor';

/* Issues #98 and #1128 together - a browser that keeps nothing, and an engine that
 * dies in the middle of fast typing, twice. The page is all there is (the rest of a
 * blocked log: `log-blocked.spec.ts`), so what it holds has to last for the next
 * crash, too. */

test('without storage every crash costs one key, the second one too', async ({ page }) => {
    test.setTimeout(90_000);
    await troubleLog(page, 'open', 'everywhere');
    await boot(page);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Kept: ');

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
