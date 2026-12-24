import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { dispatch } from './helpers/images';

/* Issue #788 — the status bar counts words as Word for the web does: the
 * body, tables, notes and tracked insertions; no headers, footers or tracked
 * deletions; `3 of 104 words` while text is selected. What a word is and the
 * remaining places are pinned natively (`crates/engine/src/count_tests.rs`);
 * this spec drives the line in the status bar with real keys. */

const words = (page: Page): Locator => page.locator('.nge-statusbar__stat[title^="Words"]');

test.beforeEach(async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+A');
});

test('the words of a selection stand in front of the total', async ({ page }) => {
    await page.keyboard.type('one two-three four–five');
    await page.keyboard.press('Enter');
    await page.keyboard.type('six');
    /* At once, before the next poll: the total is not a poll old. */
    await page.keyboard.press('Control+A');
    await expect(words(page)).toHaveText('5 of 5 words');

    await page.keyboard.press('ArrowRight');
    await expect(words(page)).toHaveText('5 words');
    await page.keyboard.press('Shift+Home');
    await expect(words(page)).toHaveText('1 of 5 words');
    /* A part of a word counts, and the number follows the selection. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    await expect(words(page)).toHaveText('1 of 5 words');
    await page.keyboard.press('Shift+End');
    await expect(words(page)).toHaveText('4 of 5 words');
    await page.keyboard.press('Shift+ArrowDown');
    await expect(words(page)).toHaveText('5 of 5 words');
    /* Typing over it: a plain total again. */
    await page.keyboard.type('x y');
    await expect(words(page)).toHaveText('2 words');
});

test('a footnote counts; a header and a tracked deletion do not', async ({ page }) => {
    await page.keyboard.type('one two three');
    await expect(words(page)).toHaveText('3 words');

    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await expect(page.getByRole('button', { name: 'Close footnote editing' })).toBeVisible();
    await page.keyboard.type('note text');
    await expect(words(page)).toHaveText('5 words');
    await page.getByRole('button', { name: 'Close footnote editing' }).click();

    await dispatch(page, { type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' });
    await page.keyboard.type('head er words');
    await settle(page);
    await dispatch(page, { type: 'EXIT_HEADER_FOOTER' });
    /* Select All is the body alone. */
    await page.keyboard.press('Control+A');
    await expect(words(page)).toHaveText('3 of 5 words');

    await dispatch(page, { type: 'TOGGLE_TRACK_CHANGES', enabled: true });
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Control+Shift+ArrowRight');
    await expect(words(page)).toHaveText('1 of 5 words');
    await page.keyboard.press('Delete');
    await expect(words(page)).toHaveText('4 words');
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+End');
    await expect(words(page)).toHaveText('5 words');
});
