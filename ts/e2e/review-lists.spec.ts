/* Issue #1168 — the lists beside the page cost a writer nothing: no key asks
 * for them, a card stays the card it was while the text changes, and whoever
 * works through them with the keyboard keeps the place. Real keys; the counting
 * wraps the client's two list questions. */
import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { card, cards, comment, commentRows, select, write } from './helpers/comments';
import { reviewRows, setTracking } from './helpers/review';

interface Asked {
    comments: number;
    changes: number;
}

/** From now on, how often the lists are asked for. */
async function counting(page: Page): Promise<() => Promise<Asked>> {
    await page.evaluate(() => {
        const client = (window as any).__engineClient;
        const asked = ((window as any).__asked = { comments: 0, changes: 0 });
        const count = (method: string, what: keyof typeof asked) => {
            const ask = client[method].bind(client);
            client[method] = () => {
                asked[what] += 1;
                return ask();
            };
        };
        count('commentsSnapshot', 'comments');
        count('revisionsSnapshot', 'changes');
    });
    return () => page.evaluate(() => ({ ...(window as any).__asked }));
}

const accept = (page: Page, row: number) =>
    reviewRows(page).nth(row).getByRole('button', { name: 'Accept revision' });

/** "one! two! three!", the marks recorded, the column open. */
async function threeChanges(page: Page): Promise<void> {
    await write(page, 'one two three');
    await setTracking(page, true);
    for (const at of [13, 7, 3]) {
        await select(page, at);
        await page.keyboard.type('!');
    }
    await expect(reviewRows(page)).toHaveCount(3);
    await settle(page);
}

test.beforeEach(({ page }) => boot(page));

test('typing asks for the lists when it pauses, and not for one nobody sees', async ({ page }) => {
    await threeChanges(page);
    await comment(page, 'Check this', 0, 3);
    const asked = await counting(page);
    await page.keyboard.type('twenty more letters.');
    await settle(page);
    await expect(reviewRows(page).first()).toContainText('twenty more letters.');
    const open = await asked();
    expect(open.comments).toBeLessThan(5);
    expect(open.changes).toBeLessThan(5);

    const show = await ribbonTool(page, 'Review', 'Show Comments');
    await show.click();
    await expect(card(page, 'Check this')).toBeHidden();
    const closed = await asked();
    await page.keyboard.type('and twenty more here');
    await settle(page);
    expect((await asked()).changes - closed.changes, 'the column is closed').toBe(0);
    await show.click();
    await expect(reviewRows(page).first()).toContainText('and twenty more here');
});

test('a click on a card goes to where its words are now, and the next key with it', async ({
    page,
}) => {
    await write(page, 'one two three');
    await comment(page, 'Check this', 4, 7);
    await select(page, 0);
    /* No answer of the engine comes between the click and the key. */
    await burst(page, [{ click: '.nge-cm__text' }, '(']);
    expect(await documentText(page)).toBe('one (two three');
    await page.keyboard.press('ControlOrMeta+z');

    await select(page, 0);
    await page.keyboard.type('So ');
    await card(page, 'Check this').locator('.nge-cm__text').click();
    await expect(card(page, 'Check this')).toHaveClass(/nge-cm__card--active/);
    await settle(page);
    await page.keyboard.type('x');
    expect(await documentText(page)).toBe('So one xtwo three');
});

test('a box one types in stays while the text changes', async ({ page }) => {
    await write(page, 'one two three');
    await comment(page, 'Check this', 4, 7);
    await select(page, 0);
    await card(page, 'Check this').getByRole('button', { name: 'Reply to comment' }).click();
    const box = card(page, 'Check this').getByPlaceholder('Reply…');
    await box.pressSequentially('Half an ');
    /* An edit that comes late: its command was sent before the box opened. */
    await page.evaluate(() => (window as any).__dispatch({ type: 'INSERT_TEXT', text: 'So ' }));
    await expect(card(page, 'Check this')).toHaveAttribute('data-anchor', 'block 0:7');
    await page.keyboard.type('answer');
    await expect(box).toHaveValue('Half an answer');
});

test('accepting with the keyboard goes on to the next change, then back to the text', async ({
    page,
}) => {
    await threeChanges(page);
    await accept(page, 1).focus();
    await page.keyboard.press('Enter');
    await expect(reviewRows(page)).toHaveCount(2);
    await expect(accept(page, 1)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(accept(page, 0)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(reviewRows(page)).toHaveCount(0);
    await page.keyboard.type('.');
    expect(await documentText(page)).toContain('.');
});

test('so does deleting a comment; resolving one stays on it', async ({ page }) => {
    await write(page, 'one two three');
    await comment(page, 'First', 0, 3);
    await comment(page, 'Second', 4, 7);
    const resolve = card(page, 'First').getByRole('button', { name: 'Resolve comment' });
    await resolve.focus();
    await page.keyboard.press('Enter');
    const reopen = card(page, 'First').getByRole('button', { name: 'Reopen comment' });
    await expect(reopen).toBeFocused();

    await card(page, 'First').getByRole('button', { name: 'Delete comment' }).focus();
    await page.keyboard.press('Enter');
    await expect(cards(page)).toHaveCount(1);
    await expect(
        card(page, 'Second').getByRole('button', { name: 'Delete comment' }),
    ).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(cards(page)).toHaveCount(0);
    expect(await commentRows(page)).toEqual([]);
    await page.keyboard.type('.');
    expect(await documentText(page)).toContain('.');
});
