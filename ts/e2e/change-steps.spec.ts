import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import {
    boot,
    documentText,
    openTab,
    scrollViewportTo,
    settle,
    viewportScroll,
} from './helpers/editor';
import { reviewRows, setTracking, showMarkup, step, viewButton } from './helpers/review';

/* Issue #47 — going from change to change with the review group's buttons:
 * Previous / Next through every story of the document, Accept / Reject and
 * move to the next, one row of the review pane. Real keys and clicks; what a
 * step selected is read back from the engine's own selection. */

test.use({ viewport: { width: 1280, height: 1000 } });

/** The words the selection covers. */
async function selected(page: Page): Promise<string> {
    await settle(page);
    return page.evaluate(async () => {
        const clip = await (window as any).__dispatch({
            type: 'GET_SELECTION_AS_CLIPBOARD',
            include_docx: false,
        });
        return clip.plain as string;
    });
}

const typing = (page: Page) => page.locator('textarea[data-nge-hidden-input]').focus();

/** An empty document, the caret in it. */
async function emptyPage(page: Page): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
}

test('Next and Previous go through the body, a table, a note and the header, and around', async ({
    page,
}) => {
    await emptyPage(page);
    await page.keyboard.type('Body ');
    await page.keyboard.press('Enter');
    await openTab(page, 'Insert');
    await page.evaluate(async () => {
        await (window as any).__dispatch({ type: 'INSERT_TABLE_AT_CARET', rows: 1, cols: 2 });
    });
    await typing(page);
    await page.keyboard.type('cell ');
    await page.keyboard.press('Control+Home');
    await openTab(page, 'References');
    await page.getByRole('button', { name: 'Insert footnote' }).click();
    await typing(page);
    await page.keyboard.type('note ');
    /* The view has followed the caret down to the note. */
    await scrollViewportTo(page, 0);
    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 40);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await page.keyboard.type('head ');

    /* One insertion in each, last to first. */
    await setTracking(page, true);
    await typing(page);
    await page.keyboard.type('H1');
    await page.keyboard.press('Escape');
    await expect(page.locator('.story-band')).toHaveCount(0);
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await page.keyboard.type('B1');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Control+End');
    await page.keyboard.type('E1');
    await expect(reviewRows(page)).toHaveCount(3);

    await page.keyboard.press('Control+Home');
    const seen: string[] = [];
    for (let i = 0; i < 4; i++) {
        await step(page, 'Next change');
        seen.push(await selected(page));
    }
    expect(seen).toEqual(['B1', 'E1', 'H1', 'B1']);
    await step(page, 'Previous change');
    expect(await selected(page)).toBe('H1');
    await expect(page.locator('.story-band')).toHaveCount(1);
    await step(page, 'Previous change');
    expect(await selected(page)).toBe('E1');
    await expect(page.locator('.story-band')).toHaveCount(0);
});

test('a step scrolls to a change far below, and leaves a view that hides it', async ({ page }) => {
    test.setTimeout(90_000);
    await emptyPage(page);
    await page.keyboard.type('Top');
    await page.evaluate(async () => {
        const d = (window as any).__dispatch;
        const text = Array.from({ length: 160 }, (_, i) => `line ${i}`).join('\n');
        await d({ type: 'PASTE_PLAIN', at: undefined, text: `\n${text}\n` });
    });
    await setTracking(page, true);
    await typing(page);
    await page.keyboard.type('END');
    await page.keyboard.press('Control+Home');
    await settle(page);
    const top = (await viewportScroll(page)).scrollTop;

    await showMarkup(page, 'No Markup');
    await step(page, 'Next change');
    await expect(viewButton(page, 'All Markup')).toBeVisible();
    expect(await selected(page)).toBe('END');
    await expect
        .poll(async () => (await viewportScroll(page)).scrollTop)
        .toBeGreaterThan(top + 1500);
    const caret = await page.locator('.caret').boundingBox();
    const view = await page.locator('.editor-viewport').boundingBox();
    expect(caret!.y).toBeGreaterThan(view!.y);
    expect(caret!.y + caret!.height).toBeLessThan(view!.y + view!.height);
});

test('Accept and Reject decide the change at hand and go on', async ({ page }) => {
    await emptyPage(page);
    await page.keyboard.type('one two three');
    await setTracking(page, true);
    await typing(page);
    await page.keyboard.press('Home');
    await page.keyboard.type('A ');
    await page.keyboard.press('End');
    await page.keyboard.type(' Z');
    for (let i = 0; i < 7; i++) await page.keyboard.press('ArrowLeft');
    for (let i = 0; i < 4; i++) await page.keyboard.press('Backspace');
    /* What is copied holds no struck text (#1102). */
    expect(await documentText(page)).toBe('A one three Z');
    await typing(page);
    await page.keyboard.press('Control+Home');

    await step(page, 'Next change');
    expect(await selected(page)).toBe('A ');
    await step(page, 'Accept and move to next');
    await expect(reviewRows(page)).toHaveCount(2);
    /* The struck word: a copy of it holds nothing, and the text below has it
     * back once it is rejected. */
    expect(await selected(page)).toBe('');
    await step(page, 'Reject and move to next');
    await expect(reviewRows(page)).toHaveCount(1);
    expect(await selected(page)).toBe(' Z');
    await step(page, 'Accept and move to next');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('A one two three Z');

    /* Nothing left to go to or to decide, and the buttons say so. */
    for (const name of ['Previous change', 'Next change', 'Accept and move to next']) {
        const button = page.getByRole('button', { name, exact: true });
        await expect(button).toBeDisabled();
        await expect(button).toHaveAttribute('title', 'The document has no tracked changes');
    }

    /* Each decision was a step of its own. */
    await typing(page);
    await page.keyboard.press('Control+z');
    await expect(reviewRows(page)).toHaveCount(1);
});

test('with a selection, everything in it is decided at once', async ({ page }) => {
    await emptyPage(page);
    await page.keyboard.type('one two three');
    await setTracking(page, true);
    await typing(page);
    await page.keyboard.type(' four');
    await page.keyboard.press('Home');
    await page.keyboard.type('zero ');
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('last');
    /* `zero `, and ` four` with the line typed behind it. */
    await expect(reviewRows(page)).toHaveCount(2);

    /* The first line: `zero `, ` four` and its mark, which Shift+End takes
       along behind the last letter (#608): the Enter goes too, `last` stays. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Shift+End');
    await step(page, 'Reject and move to next');
    await expect(reviewRows(page)).toHaveCount(1);
    expect(await documentText(page)).toBe('one two threelast');
    await typing(page);
    await page.keyboard.press('Control+z');
    await expect(reviewRows(page)).toHaveCount(2);
});

test('a row of the review pane goes to its change', async ({ page }) => {
    await emptyPage(page);
    await page.keyboard.type('one');
    await setTracking(page, true);
    await typing(page);
    await page.keyboard.type(' two');
    await page.keyboard.press('Home');
    await page.keyboard.type('zero ');
    /* Listed as they stand in the document, not as they were made. */
    await expect(reviewRows(page)).toContainText(['zero', 'two']);
    await reviewRows(page).nth(0).getByTitle('Go to this change').click();
    expect(await selected(page)).toBe('zero ');
    await reviewRows(page).nth(1).getByTitle('Go to this change').click();
    expect(await selected(page)).toBe(' two');
});
