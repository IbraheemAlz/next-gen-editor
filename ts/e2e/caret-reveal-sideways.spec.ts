import { test, expect, type Page } from '@playwright/test';
import { boot, rightToLeftHost, viewAtRest } from './helpers/editor';

/* Issue #674 - a page that is wider than the view scrolls sideways with the
 * caret, in a right-to-left host too: there the view starts at the page's right
 * end and its scroll offsets are negative, which the reveal took for 0. */

test.use({ viewport: { width: 700, height: 700 } });

/** The caret, in px from the left edge of the view, and how wide that is. */
const caretInView = (page: Page) =>
    page.evaluate(() => {
        const view = document.querySelector('.editor-viewport')!;
        const caret = document.querySelector('.caret')!.getBoundingClientRect();
        return { left: caret.left - view.getBoundingClientRect().left, width: view.clientWidth };
    });

async function expectInView(page: Page): Promise<void> {
    await viewAtRest(page);
    const caret = await caretInView(page);
    expect(caret.left).toBeGreaterThan(0);
    expect(caret.left).toBeLessThan(caret.width);
}

for (const host of ['left-to-right', 'right-to-left'] as const) {
    test(`Home and End bring the caret into view, in a ${host} host`, async ({ page }) => {
        if (host === 'right-to-left') await rightToLeftHost(page);
        await boot(page);
        await page.getByRole('combobox', { name: 'Zoom level' }).selectOption('2');
        await page.keyboard.press('ControlOrMeta+a');
        await page.keyboard.type('a line that is as wide as the page is, or nearly so, at 100 %');
        for (const key of ['Home', 'End', 'Home']) {
            await page.keyboard.press(key);
            await expectInView(page);
        }
    });
}
