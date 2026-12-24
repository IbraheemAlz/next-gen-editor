import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { card, cards, comment, commentRows, select, write } from './helpers/comments';
import { replyTo } from './helpers/replies';

/* Writing and answering comments loses no word and replaces no text (issues
 * #1165, #1164, #1166, #1169): the cards and boxes a user works with, through
 * real clicks and keys. */

test.beforeEach(async ({ page }) => {
    await boot(page);
    await write(page, 'alpha beta gamma');
});

test.describe('going to a comment leaves the text alone (#1165)', () => {
    const steps: [string, (page: Page) => Promise<void>][] = [
        ['a click on its card', (page) => card(page, 'Check this').locator('.nge-cm__text').click()],
        [
            '"Show in the document"',
            (page) => card(page, 'Check this').getByRole('button', { name: 'Go to comment' }).click(),
        ],
        [
            'Next comment',
            async (page) => (await ribbonTool(page, 'Review', 'Next comment')).click(),
        ],
        [
            'Previous comment',
            async (page) => (await ribbonTool(page, 'Review', 'Previous comment')).click(),
        ],
    ];
    for (const [what, go] of steps) {
        test(`${what}: what is typed next stands in front of the commented word`, async ({
            page,
        }) => {
            await comment(page, 'Check this', 6, 10);
            await go(page);
            await expect(card(page, 'Check this')).toHaveClass(/nge-cm__card--active/);
            await settle(page);
            await page.keyboard.type('x');
            expect(await documentText(page)).toBe('alpha xbeta gamma');
        });
    }

    test('from an open header it is the text that is gone to', async ({ page }) => {
        await comment(page, 'Check this', 6, 10);
        await (await ribbonTool(page, 'Insert', 'Edit header')).click();
        await page.keyboard.type('Heading');
        await settle(page);
        await card(page, 'Check this').locator('.nge-cm__text').click();
        await settle(page);
        await page.keyboard.type('x');
        expect(await documentText(page)).toBe('alpha xbeta gamma');
    });
});

/** Review > New Comment: its box. */
async function newComment(page: Page): Promise<Locator> {
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    return page.getByRole('dialog', { name: 'New comment' });
}
const words = (box: Locator): Locator => box.getByLabel('Comment text');

/** A click into the text, behind its last letter. */
async function clickText(page: Page): Promise<void> {
    await page.locator('.editor-page canvas').first().click({ position: { x: 400, y: 100 } });
    await settle(page);
}

test.describe('a comment that is being written (#1164)', () => {
    test('outlives a click into the document, and stays about the words it was begun on', async ({
        page,
    }) => {
        await select(page, 6, 10);
        const box = await newComment(page);
        await words(box).pressSequentially('Check this number');
        await clickText(page);
        await expect(box).toBeHidden();

        await newComment(page);
        await expect(words(box)).toHaveValue('Check this number');
        await words(box).press('End');
        await words(box).pressSequentially(' again');
        await box.getByRole('button', { name: 'Comment', exact: true }).click();
        await expect(card(page, 'Check this number again')).toBeVisible();
        expect(await commentRows(page)).toMatchObject([
            { text: 'Check this number again', start_offset: 6, end_offset: 10 },
        ]);

        await newComment(page);
        await expect(words(box), 'the one that was sent is gone').toHaveValue('');
    });

    test('is about the text that is selected now, if there is any', async ({ page }) => {
        await select(page, 6, 10);
        const box = await newComment(page);
        await words(box).pressSequentially('Check this number');
        await page.keyboard.press('Escape');
        await expect(box).toBeHidden();
        await select(page, 11, 16);
        await newComment(page);
        await expect(words(box)).toHaveValue('Check this number');
        await box.getByRole('button', { name: 'Comment', exact: true }).click();
        await expect(cards(page)).toHaveCount(1);
        expect(await commentRows(page)).toMatchObject([{ start_offset: 11, end_offset: 16 }]);
    });

    test('is there again when the document refuses it', async ({ page }) => {
        await select(page, 6, 10);
        const box = await newComment(page);
        /* No document can hold this character. */
        await words(box).fill('Half a comment\uffff');
        await box.getByRole('button', { name: 'Comment', exact: true }).click();
        await expect(page.locator('.nge-toast__message')).toBeVisible();
        await expect(words(box)).toHaveValue('Half a comment\uffff');
    });

    test('goes with Cancel, and with its document', async ({ page }) => {
        const box = await newComment(page);
        await words(box).fill('Not this one');
        await box.getByRole('button', { name: 'Cancel' }).click();
        await newComment(page);
        await expect(words(box)).toHaveValue('');

        await words(box).fill('About the old text');
        await page.keyboard.press('Escape');
        await replyTo(page, ['CLOSE_DOCUMENT'], async () => {
            await page.locator('.nge-fm__trigger').click();
            await page.getByRole('menuitem', { name: /^New/ }).click();
            await page.getByRole('button', { name: 'Don’t save' }).click();
        });
        await settle(page);
        await newComment(page);
        await expect(words(box)).toHaveValue('');
    });
});

test.describe('an answer that is being written (#1164)', () => {
    const answer = (page: Page, to: string): Locator => card(page, to).getByPlaceholder('Reply…');
    const reply = (page: Page, to: string): Promise<void> =>
        card(page, to).getByRole('button', { name: 'Reply to comment' }).click();

    test('outlives an answer to another comment and a second press on Reply', async ({ page }) => {
        await comment(page, 'First', 0, 5);
        await comment(page, 'Second', 6, 10);
        await reply(page, 'First');
        await answer(page, 'First').pressSequentially('Half an answer');
        await reply(page, 'Second');
        await answer(page, 'Second').pressSequentially('Done');
        await expect(answer(page, 'First')).toHaveValue('Half an answer');
        await reply(page, 'First');
        await expect(answer(page, 'First')).toHaveValue('Half an answer');
        await card(page, 'First').getByRole('button', { name: 'Cancel' }).click();
        await expect(answer(page, 'First')).toHaveCount(0);
        await expect(answer(page, 'Second')).toHaveValue('Done');
    });

    test('outlives the closed column', async ({ page }) => {
        await comment(page, 'First', 0, 5);
        await reply(page, 'First');
        await answer(page, 'First').pressSequentially('Half an answer');
        const show = await ribbonTool(page, 'Review', 'Show Comments');
        await show.click();
        await expect(card(page, 'First')).toBeHidden();
        await show.click();
        await expect(answer(page, 'First')).toBeVisible();
        await expect(answer(page, 'First')).toHaveValue('Half an answer');
    });

    test('outlives a crash of the engine and the undo of its comment', async ({ page }) => {
        await comment(page, 'First', 0, 5);
        await reply(page, 'First');
        await answer(page, 'First').pressSequentially('Half an answer');
        await crash(page);
        await expect(answer(page, 'First')).toHaveValue('Half an answer');

        await clickText(page);
        await page.keyboard.press('ControlOrMeta+z');
        await expect(cards(page)).toHaveCount(0);
        await page.keyboard.press('ControlOrMeta+y');
        await expect(answer(page, 'First')).toHaveValue('Half an answer');
    });

    test('never stands under another comment that got the number', async ({ page }) => {
        await comment(page, 'First', 0, 5);
        const [first] = await commentRows(page);
        await reply(page, 'First');
        await answer(page, 'First').pressSequentially('Half an answer');
        await clickText(page);
        await page.keyboard.press('ControlOrMeta+z');
        await expect(cards(page)).toHaveCount(0);
        /* The date of a comment says its second. */
        await page.waitForTimeout(1100);
        await comment(page, 'Second', 6, 10);
        expect((await commentRows(page))[0]!.id).toBe(first!.id);
        await expect(answer(page, 'Second')).toHaveCount(0);
    });

    test('is not thrown away in an open header (#1166)', async ({ page }) => {
        await comment(page, 'First', 0, 5);
        await reply(page, 'First');
        await answer(page, 'First').pressSequentially('Half an answer');
        await (await ribbonTool(page, 'Insert', 'Edit header')).click();
        await settle(page);
        /* Pressed there: the document takes it, or the button is grey. */
        const send = card(page, 'First').getByRole('button', { name: 'Reply', exact: true });
        await send.evaluate((button: HTMLButtonElement) => button.click());
        await settle(page);
        const listed = card(page, 'First').locator('.nge-cm__reply');
        if ((await listed.count()) === 0) {
            await expect(answer(page, 'First')).toHaveValue('Half an answer');
            const close = 'Close header/footer editing';
            await (await ribbonTool(page, 'Header & Footer', close)).click();
            await send.click();
        }
        await expect(listed).toContainText('Half an answer');
        await expect(answer(page, 'First')).toHaveCount(0);
    });

    test('is still there when the document refuses it', async ({ page }) => {
        await comment(page, 'First', 0, 5);
        await reply(page, 'First');
        await answer(page, 'First').fill('Half an answer\uffff');
        await card(page, 'First').getByRole('button', { name: 'Reply', exact: true }).click();
        await expect(page.locator('.nge-toast__message')).toBeVisible();
        await expect(answer(page, 'First')).toHaveValue('Half an answer\uffff');
        await answer(page, 'First').fill('A whole answer');
        await card(page, 'First').getByRole('button', { name: 'Reply', exact: true }).click();
        await expect(card(page, 'First').locator('.nge-cm__reply')).toContainText('A whole answer');
        await expect(answer(page, 'First')).toHaveCount(0);
    });
});

test.describe('whose name it carries (#1169)', () => {
    /** The settings' "Your name", as a user fills it in. */
    async function sayWho(page: Page, name: string): Promise<void> {
        await page.getByRole('button', { name: 'Settings' }).click();
        await page.getByRole('menuitem', { name: /^Your name/ }).click();
        const box = page.getByRole('dialog', { name: 'Your name' }).getByRole('textbox');
        await expect(box).toBeFocused();
        await box.fill(name);
        await page.keyboard.press('Enter');
        await expect(box).toHaveCount(0);
    }

    test('an answer is signed with the name given in New Comment', async ({ page }) => {
        const box = await newComment(page);
        await box.getByLabel('Author').fill('Reviewer A');
        await words(box).fill('Check this');
        await box.getByRole('button', { name: 'Comment', exact: true }).click();
        const mine = card(page, 'Check this');
        await mine.getByRole('button', { name: 'Reply to comment' }).click();
        await mine.getByPlaceholder('Reply…').fill('Checked');
        await mine.getByRole('button', { name: 'Reply', exact: true }).click();
        await expect(mine.locator('.nge-cm__reply .nge-cm__author')).toHaveText('Reviewer A');
        expect((await commentRows(page)).map((row) => row.author)).toEqual([
            'Reviewer A',
            'Reviewer A',
        ]);
    });

    test('the settings take it, the browser keeps it, and recorded changes carry it', async ({
        page,
    }) => {
        await sayWho(page, 'Reviewer B');
        await page.keyboard.type('x');
        expect(await documentText(page), 'the keys are the document’s again').toContain('x');

        await boot(page);
        await write(page, 'alpha beta gamma');
        const box = await newComment(page);
        await expect(box.getByLabel('Author')).toHaveValue('Reviewer B');
        await box.getByRole('button', { name: 'Cancel' }).click();
        await (await ribbonTool(page, 'Review', 'Track changes')).click();
        await clickText(page);
        await page.keyboard.type('!');
        await expect(page.locator('.nge-tc__author')).toHaveText('Reviewer B');
    });

    test('another tab of the same browser follows', async ({ page, context }) => {
        const other = await context.newPage();
        await boot(other);
        await sayWho(page, 'Reviewer C');
        const box = await newComment(other);
        await expect(box.getByLabel('Author')).toHaveValue('Reviewer C');
    });
});
