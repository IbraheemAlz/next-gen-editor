import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { card, cards, comment, commentRows, select, write } from './helpers/comments';
import { reviewRows, setTracking } from './helpers/review';

/* The column with comments and changes, by somebody who uses no mouse. */

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
const goRound = (page: Page) => page.keyboard.press('ControlOrMeta+F6');
const openTab = (page: Page) => page.locator('.nge-ribbon [role="tab"][aria-selected="true"]');

/** Three paragraphs, a comment on the first word of each. */
async function threeComments(page: Page): Promise<void> {
    await boot(page);
    await write(page, 'one apple\ntwo pears\nthree plums');
    await comment(page, 'Which apple?', 0, 3, 0);
    await comment(page, 'Which pears?', 0, 3, 1);
    await comment(page, 'Which plums?', 0, 5, 2);
    await expect(cards(page)).toHaveCount(3);
}

test('Ctrl+F6 goes round: the text, the ribbon, the column; with Shift the other way', async ({
    page,
}) => {
    await boot(page);
    /* Nothing in the column, so it is closed: passed over. */
    await write(page, 'one apple');
    await goRound(page);
    await expect(openTab(page)).toBeFocused();
    await goRound(page);
    await expect(input(page)).toBeFocused();

    await comment(page, 'Which apple?', 0, 3);
    await goRound(page);
    await expect(openTab(page)).toBeFocused();
    await goRound(page);
    await expect(card(page, 'Which apple?')).toBeFocused();
    await goRound(page);
    await expect(input(page)).toBeFocused();

    await page.keyboard.press('ControlOrMeta+Shift+F6');
    await expect(card(page, 'Which apple?')).toBeFocused();
    await page.keyboard.press('ControlOrMeta+Shift+F6');
    await expect(openTab(page)).toBeFocused();
});

test('the arrows go from card to card, Enter shows the text of one, Escape goes there', async ({
    page,
}) => {
    await threeComments(page);
    /* The card of the comment at the caret has the focus first. */
    await select(page, 2, 2, 2);
    await page.keyboard.press('ControlOrMeta+Shift+F6');
    await expect(card(page, 'Which plums?')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(card(page, 'Which plums?')).toBeFocused();
    await page.keyboard.press('Home');
    await expect(card(page, 'Which apple?')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(card(page, 'Which pears?')).toBeFocused();

    await page.keyboard.press('Enter');
    await expect(card(page, 'Which pears?')).toHaveClass(/nge-cm__card--active/);
    await page.keyboard.press('Escape');
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('only ');
    await settle(page);
    expect(await documentText(page)).toBe('one apple\nonly two pears\nthree plums');
});

test('a card is answered with the keys, and Escape loses no begun answer', async ({ page }) => {
    await threeComments(page);
    await page.keyboard.press('ControlOrMeta+Shift+F6');
    await page.keyboard.press('Home');
    const first = card(page, 'Which apple?');
    /* From the card to its Reply button. */
    for (let i = 0; i < 8; i++) {
        if (await first.locator('.nge-cm__answer').evaluate((el) => el === document.activeElement)) break;
        await page.keyboard.press('Tab');
    }
    await page.keyboard.press('Enter');
    const box = first.locator('.nge-cm__reply-textarea');
    await expect(box).toBeFocused();
    await page.keyboard.type('The red one');
    /* The arrows belong to the box one writes in. */
    await page.keyboard.press('ArrowUp');
    await expect(box).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(input(page)).toBeFocused();
    await expect(box).toHaveValue('The red one');
    await box.focus();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await expect(first.locator('.nge-cm__reply')).toHaveCount(1);
    expect((await commentRows(page)).filter((c) => c.parent_id != null)).toMatchObject([
        { text: 'The red one' },
    ]);
});

test('changes and comments are one walk', async ({ page }) => {
    await boot(page);
    await write(page, 'one apple');
    await setTracking(page, true);
    await page.keyboard.press('End');
    await page.keyboard.type(' more');
    await comment(page, 'Which apple?', 0, 3);
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(cards(page)).toHaveCount(1);
    await page.keyboard.press('ControlOrMeta+Shift+F6');
    await page.keyboard.press('Home');
    const change = reviewRows(page).first().locator('.nge-tc__goto');
    await expect(change).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(card(page, 'Which apple?')).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(change).toBeFocused();
    /* Its buttons are a Tab away, and the arrows go on from them, too. */
    await page.keyboard.press('Tab');
    await page.keyboard.press('ArrowDown');
    await expect(card(page, 'Which apple?')).toBeFocused();
});
