import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { card, cards, comment, commentRows, write } from './helpers/comments';
import { holdNextEngine } from './helpers/event-log';

/* Issue #1265 - whoever answers a comment while the engine crashes goes on
 * writing the answer. Its box went with the engine and came back without the
 * focus: the rest of the answer was lost, letter by letter.
 *
 * Real keys. The next engine is held back until the test calls it. */

/* Two starts of the engine in each. */
test.describe.configure({ timeout: 120_000 });

/** The engine dies; the next one comes when the answer is called. */
async function die(page: Page): Promise<() => Promise<void>> {
    const engineComes = await holdNextEngine(page);
    await page.evaluate(async () => {
        const w = window as any;
        await w.__engineClient.armTrap(1);
        await w.__dispatch({ type: 'PING' }).catch(() => undefined);
    });
    await expect(page.locator('.boot-overlay')).toHaveText(
        'Restoring your document… You can go on typing.',
    );
    return engineComes;
}

test('an answer is written on through a crash, and sent', async ({ page }) => {
    await boot(page);
    await write(page, 'The price is 100');
    await comment(page, 'Check this', 4, 9);
    const about = card(page, 'Check this');
    await about.getByRole('button', { name: 'Reply to comment' }).click();
    const answer = about.getByPlaceholder('Reply…');
    await answer.pressSequentially('Are you ');

    const engineComes = await die(page);
    await expect(answer).toBeFocused();
    await page.keyboard.type('sure');
    await expect(answer).toHaveValue('Are you sure');
    /* Nobody is there to do any of it. */
    for (const name of ['Go to comment', 'Resolve comment', 'Delete comment']) {
        await expect(about.getByRole('button', { name })).toBeDisabled();
    }
    const send = about.getByRole('button', { name: 'Reply', exact: true });
    await expect(send).toBeDisabled();
    await expect(page.locator('.nge-cm__error')).toHaveCount(0);

    await engineComes();
    await page.keyboard.type('?');
    await expect(answer).toHaveValue('Are you sure?');
    await send.click();
    await expect(about.locator('.nge-cm__reply')).toContainText('Are you sure?');
    await expect(answer).toHaveCount(0);
    expect((await commentRows(page)).map((row) => row.text)).toEqual([
        'Check this',
        'Are you sure?',
    ]);
    expect(await documentText(page)).toBe('The price is 100');
});

test('so is the correction of a comment', async ({ page }) => {
    await boot(page);
    await write(page, 'The price is 100');
    await comment(page, 'Check this', 4, 9);
    await cards(page).getByRole('button', { name: 'Edit comment' }).click();
    const box = cards(page).getByRole('textbox', { name: 'Edit comment' });
    await expect(box).toBeFocused();
    await page.keyboard.type(' again');

    const engineComes = await die(page);
    await expect(box).toBeFocused();
    await page.keyboard.type(' now');
    /* There is no engine to keep it: the box stays. */
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(box).toHaveValue('Check this again now');

    await engineComes();
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(box).toHaveCount(0);
    await expect(cards(page)).toContainText('Check this again now');
    expect((await commentRows(page)).map((row) => row.text)).toEqual(['Check this again now']);
});

/* Its buttons name a comment by its number, which the other document has too. */
test('the comments of this document go before a session is brought back', async ({ page }) => {
    await boot(page);
    page.on('dialog', (d) => void d.accept());
    await write(page, 'The last session');
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await write(page, 'Another text');
    await comment(page, 'Check this', 0, 7);
    const engineComes = await holdNextEngine(page);
    await page.getByRole('button', { name: 'Recover', exact: true }).click();
    await expect(page.locator('.boot-overlay')).toBeVisible();
    await expect(cards(page)).toHaveCount(0);
    await engineComes();
    await settle(page);
    expect(await documentText(page)).toBe('The last session');
    await expect(cards(page)).toHaveCount(0);
});
