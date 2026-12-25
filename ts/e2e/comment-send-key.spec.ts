import { test, expect } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { card, commentRows, select, write } from './helpers/comments';

/* Found by walking: Ctrl+Enter kept the correction of a comment, but in the box
 * of a new one and of a reply it did nothing, and Escape, pressed next, closed
 * the box with the comment unsent. The help pages of Word and of Google Docs
 * name this key for sending. */
test('Ctrl+Enter sends a new comment and a reply, Enter alone begins a line', async ({ page }) => {
    await boot(page);
    await write(page, 'one two three');
    await select(page, 4, 7);
    await page.keyboard.press('ControlOrMeta+Alt+m');
    const box = page.getByRole('textbox', { name: 'Comment text' });
    await expect(box).toBeFocused();
    /* Without words there is nothing to send. */
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(box).toBeFocused();
    await page.keyboard.type('Which two?\nOf these');
    await expect(box).toHaveValue('Which two?\nOf these');
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(box).toHaveCount(0);
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();

    const it = card(page, 'Which two?');
    await expect(it).toBeVisible();
    await it.getByRole('button', { name: 'Reply to comment' }).click();
    await page.keyboard.type('The second');
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(it.locator('.nge-cm__reply')).toHaveText(/The second/);
    await expect(it.getByPlaceholder('Reply…')).toHaveCount(0);

    expect(await commentRows(page)).toMatchObject([
        { text: 'Which two?\nOf these', start_offset: 4, end_offset: 7 },
        { text: 'The second' },
    ]);
    expect(await documentText(page)).toBe('one two three');
});
