import { test, expect } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { card, comment, write } from './helpers/comments';

/* Writing and answering comments loses no word and replaces no text (issues
 * #1165, #1164, #1166, #1169): the cards and boxes a user works with, through
 * real clicks and keys. */

test.beforeEach(async ({ page }) => {
    await boot(page);
    await write(page, 'alpha beta gamma');
});

test.describe('going to a comment leaves the text alone (#1165)', () => {
    const steps: [string, (page: import('@playwright/test').Page) => Promise<void>][] = [
        ['a click on its card', (page) => card(page, 'Check this').locator('.nge-cm__text').click()],
        [
            '"Show in the document"',
            (page) => card(page, 'Check this').getByRole('button', { name: 'Go to comment' }).click(),
        ],
        [
            'Next comment',
            async (page) => (await ribbonTool(page, 'Review', 'Next comment')).click(),
        ],
        [
            'Previous comment',
            async (page) => (await ribbonTool(page, 'Review', 'Previous comment')).click(),
        ],
    ];
    for (const [what, go] of steps) {
        test(`${what}: what is typed next stands in front of the commented word`, async ({
            page,
        }) => {
            await comment(page, 'Check this', 6, 10);
            await go(page);
            await expect(card(page, 'Check this')).toHaveClass(/nge-cm__card--active/);
            await settle(page);
            await page.keyboard.type('x');
            expect(await documentText(page)).toBe('alpha xbeta gamma');
        });
    }

    test('from an open header it is the text that is gone to', async ({ page }) => {
        await comment(page, 'Check this', 6, 10);
        await (await ribbonTool(page, 'Insert', 'Edit header')).click();
        await page.keyboard.type('Heading');
        await settle(page);
        await card(page, 'Check this').locator('.nge-cm__text').click();
        await settle(page);
        await page.keyboard.type('x');
        expect(await documentText(page)).toBe('alpha xbeta gamma');
    });
});
