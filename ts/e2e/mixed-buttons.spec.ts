/* Issue #308 - a selection that is raised, lowered or in capitals in part: its
 * button is hatched, as Bold is, and the first press gives it to all of it. */
import { test, expect } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';

test('a button says when only a part of the selection has it', async ({ page }) => {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Some text');
    for (const name of ['Superscript', 'Subscript', 'All caps', 'Small caps', 'Bold']) {
        await page.keyboard.press('End');
        for (let i = 0; i < 4; i++) await page.keyboard.press('Shift+ArrowLeft');
        await settle(page);
        const button = await ribbonTool(page, 'Home', name);
        await button.click();
        await settle(page);
        await expect(button, `${name}: a word`).toHaveAttribute('data-mixed', 'false');
        await expect(button).toHaveAttribute('aria-pressed', 'true');

        await page.keyboard.press('ControlOrMeta+a');
        await settle(page);
        await expect(button, `${name}: in part`).toHaveAttribute('data-mixed', 'true');
        await expect(button, 'and a screen reader says so').toHaveAttribute('aria-pressed', 'mixed');

        await button.click();
        await settle(page);
        await expect(button, `${name}: all of it`).toHaveAttribute('data-mixed', 'false');
        await expect(button).toHaveAttribute('aria-pressed', 'true');

        await button.click();
        await settle(page);
        await expect(button, `${name}: none of it`).toHaveAttribute('data-mixed', 'false');
        await expect(button).toHaveAttribute('aria-pressed', 'false');
    }
});
