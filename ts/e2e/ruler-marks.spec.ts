import { test, expect } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';

/* The marks of the ruler: each key made it throw all of them away and build
 * them again, nearly everything the page did for that key. */

test('typing leaves the marks of the ruler alone, another direction draws them anew', async ({
    page,
}) => {
    await boot(page);
    await page.locator('.editor-page').first().click({ position: { x: 40, y: 40 } });
    await settle(page);
    const marks = await page.locator('.nge-ruler__tick').elementHandles();
    expect(marks.length).toBeGreaterThan(50);
    const numbers = page.locator('.nge-ruler__tick-label');
    await expect(numbers.first()).toHaveText('1');

    await page.keyboard.type('abc');
    await page.keyboard.press('Enter');
    await settle(page);
    const kept = await Promise.all(marks.map((mark) => mark.evaluate((el) => el.isConnected)));
    expect(kept.filter((is) => is)).toHaveLength(marks.length);

    /* The paragraph starts at the right now: the numbers go down from the left. */
    await (await ribbonTool(page, 'Home', 'Right to left')).click();
    await settle(page);
    await expect(numbers.first()).toHaveText('6');
});
