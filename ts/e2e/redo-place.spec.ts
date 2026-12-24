import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';

/* Issue #1259 — the last Ctrl+Y ends where the writing was when the undoing
 * began. It used to leave the caret in the footnote, header or text box the
 * steps had come through, and the next letters went in there unseen: "one
 * two three" with a note behind "two", all undone, all redone, "X" typed, and
 * the note read "myX note".
 *
 * Only real keys and buttons. */

const KEYS = 8;

/** All of it back and all of it again, then a letter. */
async function backAndForth(page: Page): Promise<void> {
    for (let i = 0; i < KEYS; i++) await page.keyboard.press('Control+z');
    await settle(page);
    expect(await page.locator('.a11y-mirror > p').first().textContent()).not.toContain('one');
    for (let i = 0; i < KEYS; i++) await page.keyboard.press('Control+y');
    await page.keyboard.type('X');
    await settle(page);
}

const focus = (page: Page) => page.locator('textarea[data-nge-hidden-input]').focus();

test('behind a footnote', async ({ page }) => {
    await boot(page);
    await focus(page);
    await page.keyboard.type('one two');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await focus(page);
    await page.keyboard.type('my note');
    await page.keyboard.press('Escape');
    await page.keyboard.type(' three');
    await backAndForth(page);
    expect(await documentText(page)).toContain('threeX');
    await expect(page.locator('.a11y-mirror')).toContainText('my note');
});

test('behind a header', async ({ page }) => {
    await boot(page);
    await focus(page);
    await page.keyboard.type('one two');
    await settle(page);
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    await page.mouse.dblclick(card.x + card.width / 2, card.y + 40);
    await expect(page.getByRole('button', { name: 'Close header/footer editing' })).toBeVisible();
    await page.keyboard.type('on top');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+End');
    await page.keyboard.type(' three');
    await backAndForth(page);
    expect(await documentText(page)).toBe('one two threeX');
    await expect(page.locator('.a11y-mirror [role="banner"]')).toHaveText('on top');
});

test('behind a text box', async ({ page }) => {
    await boot(page);
    await focus(page);
    await page.keyboard.type('one two');
    await settle(page);
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    const close = page.getByRole('button', { name: 'Close text box editing' });
    await expect(close).toBeVisible();
    await focus(page);
    await page.keyboard.type('in the box');
    await page.keyboard.press('Escape');
    await expect(close).toHaveCount(0);
    await page.keyboard.press('Control+End');
    await page.keyboard.type(' three');
    await backAndForth(page);
    await expect(page.locator('.a11y-mirror > p').first()).toContainText('threeX');
    await expect(page.locator('.a11y-mirror > [role="group"]')).toHaveText('in the box');
});
