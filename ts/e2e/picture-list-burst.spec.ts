import { test, expect } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { images, insertPng } from './helpers/images';

/* Issue #674 - every paint asks the engine where the pictures are. While one
 * types fast in a document with pictures, a question stood behind each
 * letter; now one is under way and at most one waits. */

test('forty letters at once ask for the pictures a few times, and the last answer counts', async ({
    page,
}) => {
    await boot(page);
    await insertPng(page, 'teal');
    await page.keyboard.press('Control+Home');
    await settle(page);
    const asked = await page.evaluateHandle(() => {
        const count = { of: 0 };
        (window as any).__engineClient.observeCommands({
            posted: (cmd: { type: string }) => {
                if (cmd.type === 'GET_IMAGE_RECTS') count.of += 1;
            },
            answered: () => {},
            event: () => {},
        });
        return count;
    });
    await burst(page, [...Array<string>(40).fill('m'), { key: 'Enter' }]);
    await settle(page);
    await settle(page);
    const times = (await asked.jsonValue()).of;
    expect(times).toBeGreaterThan(0);
    expect(times).toBeLessThanOrEqual(6);

    /* The picture moved down with the text, and a click finds it there. */
    const [picture] = await images(page);
    const dpr = await page.evaluate(() => devicePixelRatio);
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(
        card.x + (picture!.rect.x + picture!.rect.w / 2) / dpr,
        card.y + (picture!.rect.y + picture!.rect.h / 2) / dpr,
    );
    await expect(page.locator('.caret')).toHaveCount(0);
});
