import { test, expect, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { boot, ribbonTool, settle, viewAtRest, viewportScroll } from './helpers/editor';
import {
    decideAll,
    openThroughFileMenu,
    partXml,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
    showMarkup,
    viewButton,
} from './helpers/review';

/* Issues #47 / #67 — the four markup views, chosen from the review group's
 * menu. What the page shows is read from the screen-reader mirror and from a
 * real copy, which follow the page. */

test.use({ viewport: { width: 1280, height: 1400 } });

const paragraphs = (page: Page) => page.locator('.a11y-mirror > p');

/** What Ctrl+A, Ctrl+C puts on the clipboard. */
async function copyAll(page: Page): Promise<string> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    const clip = await copied(page, () => page.keyboard.press('Control+c'));
    return String(clip['text/plain']);
}

/** Three paragraphs; then, with Track Changes on: `quick ` deleted, ` dog`
 *  typed at the end of the first, and the second joined to the third. */
async function review(page: Page): Promise<void> {
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    await page.keyboard.type('The quick brown fox');
    await page.keyboard.press('Enter');
    await page.keyboard.type('second');
    await page.keyboard.press('Enter');
    await page.keyboard.type(' third');
    await setTracking(page, true);
    await page.keyboard.press('Home');
    await page.keyboard.press('Backspace');
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 6; i++) await page.keyboard.press('Shift+ArrowRight');
    await page.keyboard.press('Delete');
    await page.keyboard.press('End');
    await page.keyboard.type(' dog');
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(3);
}

test.beforeEach(async ({ context, page }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    await review(page);
});

test('each view shows its text, and the document stays as it is', async ({ page }) => {
    await expect(paragraphs(page)).toHaveText(['The quick brown fox dog', 'second', ' third']);

    await showMarkup(page, 'No Markup');
    await expect(paragraphs(page)).toHaveText(['The brown fox dog', 'second third']);
    expect(await copyAll(page)).toBe('The brown fox dog\nsecond third');
    await expect(page.locator('.nge-change-bar')).toHaveCount(0);

    await showMarkup(page, 'Original');
    await expect(paragraphs(page)).toHaveText(['The quick brown fox', 'second', ' third']);
    expect(await copyAll(page)).toBe('The quick brown fox\nsecond\n third');

    await showMarkup(page, 'Simple Markup');
    await expect(paragraphs(page)).toHaveText(['The brown fox dog', 'second third']);
    /* It reads like No Markup, and has the bars all the same (#1126). */
    const bars = page.locator('.nge-change-bar');
    await expect(bars).toHaveCount(1);
    await showMarkup(page, 'No Markup');
    await expect(bars).toHaveCount(0);
    await showMarkup(page, 'Simple Markup');
    await expect(bars).toHaveCount(1);

    /* The changes are all there, in the pane and in the file. */
    await expect(reviewRows(page)).toHaveCount(3);
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(xml).toContain('<w:delText xml:space="preserve">quick </w:delText>');
    expect(xml).toContain(' dog</w:t>');

    /* No view is a step to undo. */
    await showMarkup(page, 'All Markup');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await expect(paragraphs(page).first()).toHaveText('The quick brown fox');
});

test('a view is not saved: a reopened document shows every mark', async ({ page }) => {
    await showMarkup(page, 'No Markup');
    const saved = await saveThroughFileMenu(page);
    await openThroughFileMenu(page, saved);
    await expect(viewButton(page, 'All Markup')).toBeVisible();
    await expect(paragraphs(page)).toHaveText(['The quick brown fox dog', 'second', ' third']);
    await expect(reviewRows(page)).toHaveCount(3);
});

test('No Markup: keys act on what is seen, and are recorded', async ({ page }) => {
    await showMarkup(page, 'No Markup');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    /* `The |brown`: the deleted word between is no stop. */
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Backspace');
    await page.keyboard.type('B');
    await expect(paragraphs(page).first()).toHaveText('The Brown fox dog');

    await showMarkup(page, 'All Markup');
    await expect(paragraphs(page).first()).toHaveText('The Bquick brown fox dog');
    await decideAll(page, 'Reject');
    await expect(paragraphs(page)).toHaveText(['The quick brown fox', 'second', ' third']);
});

test('Original is for reading: an edit is refused with the reason, its buttons are off', async ({
    page,
}) => {
    await showMarkup(page, 'Original');
    const bold = await ribbonTool(page, 'Home', 'Bold');
    await expect(bold).toBeDisabled();
    await expect(bold).toHaveAttribute('title', /Original view/);

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('x');
    await expect(page.locator('.nge-toast')).toContainText('choose another markup view');
    await expect(paragraphs(page).first()).toHaveText('The quick brown fox');

    await showMarkup(page, 'All Markup');
    await expect(bold).toBeEnabled();
    await expect(paragraphs(page).first()).toHaveText('The quick brown fox dog');
});

test('a click on a bar shows the changes, another one puts them away', async ({ page }) => {
    await showMarkup(page, 'Simple Markup');
    const bars = page.locator('.nge-change-bar');
    /* Both paragraphs changed and are next to each other: one bar. */
    await expect(bars).toHaveCount(1);
    /* The caret of this view, not the one All Markup left there. */
    await settle(page);
    const caret = await page.locator('.caret').boundingBox();
    await bars.first().click();
    await expect(viewButton(page, 'All Markup')).toBeVisible();
    await expect(paragraphs(page).first()).toHaveText('The quick brown fox dog');
    await bars.first().click();
    await expect(viewButton(page, 'Simple Markup')).toBeVisible();
    await expect(paragraphs(page).first()).toHaveText('The brown fox dog');
    await settle(page);
    expect((await page.locator('.caret').boundingBox())?.x).toBeCloseTo(caret!.x, 0);

    await decideAll(page, 'Accept');
    await expect(bars).toHaveCount(0);
});

/* Issue #1389 — the engine names the bars of the pages that have a canvas. */
test('a page that is scrolled to has its bar to click on', async ({ page }) => {
    await page.keyboard.press('Control+End');
    const card = (n: number) => page.locator(`.editor-page[data-page-index="${n}"]`);
    for (let n = 1; n <= 9; n++) {
        await page.keyboard.press('Control+Enter');
        await expect(card(n).locator('.caret')).toHaveCount(1);
    }
    await page.keyboard.type('the last page');
    await viewAtRest(page);
    const last = card(9);
    const bar = last.locator('.nge-change-bar');
    await expect(bar).toHaveCount(1);
    const { scrollTop } = await viewportScroll(page);

    /* One more change while that page has none. */
    await page.keyboard.press('Control+Home');
    await expect(last.locator('canvas')).toHaveCount(0);
    await page.keyboard.type('x');
    await viewAtRest(page);

    /* The page can get its canvas after the scroll's last command, and nothing
       need follow it: only a page under test asks for the statistics every 5
       seconds. */
    const sending = (on: boolean) =>
        page.evaluate((on) => {
            const w = window as any;
            w.__send ??= w.__engineClient.dispatch;
            w.__engineClient.dispatch = on ? w.__send : () => new Promise(() => undefined);
        }, on);
    await sending(false);
    await page.locator('.editor-viewport').evaluate((v, y) => (v.scrollTop = y), scrollTop);
    await expect(bar).toHaveCount(1);
    await sending(true);
    await bar.click();
    await expect(viewButton(page, 'Simple Markup')).toBeVisible();
});

test('find counts what the page shows', async ({ page }) => {
    await showMarkup(page, 'No Markup');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+f');
    await page.getByRole('textbox', { name: 'Search in document' }).fill('quick');
    const count = page.locator('.nge-navigation__count > p');
    await expect(count).toHaveText('No results');
    await showMarkup(page, 'Original');
    await expect(count).toHaveText('1 result');
});
