import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { card, commentRows, select, write } from './helpers/comments';

/* Issue #1280 — Ctrl+Alt+M begins a comment on the selected words, as in Word
 * for the web, on whichever tab one is. Without it, what one types next
 * replaces them. */

const KEY = 'ControlOrMeta+Alt+m';
const box = (page: Page) => page.getByRole('textbox', { name: 'Comment text' });
const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

/** The box is sent with the keys: past Cancel to Comment. */
async function send(page: Page): Promise<void> {
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
}

test.beforeEach(async ({ page }) => {
    await boot(page);
    await write(page, 'one two three');
    await select(page, 4, 7);
});

test('the key opens the box, and the words typed next are the comment', async ({ page }) => {
    await page.keyboard.press(KEY);
    await page.keyboard.type('Please check this word');
    await expect(box(page)).toHaveValue('Please check this word');
    await send(page);
    await expect(card(page, 'Please check this word')).toBeVisible();
    expect(await commentRows(page)).toMatchObject([
        { text: 'Please check this word', start_offset: 4, end_offset: 7 },
    ]);
    await expect(input(page)).toBeFocused();
    expect(await documentText(page)).toBe('one two three');

    const button = await ribbonTool(page, 'Review', 'New comment');
    await expect(button).toHaveAttribute('title', /\(Ctrl\+Alt\+M\)$/);
});

test('it works on an Arabic keyboard, and Escape keeps the words that were begun', async ({
    page,
}) => {
    const cdp = await page.context().newCDPSession(page);
    const press = { modifiers: 3, key: 'ة', code: 'KeyM', windowsVirtualKeyCode: 77 };
    await cdp.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...press });
    await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', ...press });
    await expect(box(page)).toBeFocused();
    await page.keyboard.type('راجع هذه الكلمة');
    await page.keyboard.press('Escape');
    await expect(box(page)).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await page.keyboard.press(KEY);
    await expect(box(page)).toHaveValue('راجع هذه الكلمة');
    await send(page);
    await expect(card(page, 'راجع هذه الكلمة')).toBeVisible();
    expect(await documentText(page)).toBe('one two three');
});

test('where a comment is refused, the key says why, and nothing is typed over', async ({ page }) => {
    await page.evaluate(() =>
        (window as any).__dispatch({ type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' }),
    );
    await page.keyboard.type('the head');
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press(KEY);
    const why = page.getByRole('dialog', { name: 'New comment' });
    await expect(why).toContainText('Not available while editing a header');
    /* Neither the space nor Enter presses the button in the box. */
    await page.keyboard.type('Please check\nthis word');
    await expect(why).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(why).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await settle(page);
    const head = await page.evaluate(async () => {
        await (window as any).__dispatch({ type: 'SELECT_ALL' });
        return (await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' })).plain;
    });
    expect(head.trim()).toBe('the head');
});
