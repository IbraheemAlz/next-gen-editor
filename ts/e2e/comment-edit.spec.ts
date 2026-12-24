import { test, expect, type Locator, type Page } from '@playwright/test';
import { commentedDocx, commentsXml, extendedXml } from './helpers/comment-docx';
import { protectionSettingsXml } from './helpers/docx';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { openThroughFileMenu, partXml } from './helpers/review';

/* Issue #1180 - the text of a comment and of a reply can be corrected: "Edit"
 * on the card, Ctrl+Enter keeps, Escape gives the old text back. Through the
 * real buttons and keys, and the saved file. */

/** The comments as a user meets them: the root cards of the column. */
const cards = (page: Page): Locator => page.locator('.nge-cm__card');
const cardOf = (page: Page, text: string): Locator => cards(page).filter({ hasText: text });
const box = (page: Page): Locator => page.locator('.nge-cm__edit-box');
const editButton = (within: Locator, what: 'comment' | 'reply' = 'comment'): Locator =>
    within.getByRole('button', { name: `Edit ${what}`, exact: true });
const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');

/** What the document says: every comment with its text, by its number. */
const texts = (page: Page): Promise<string[]> =>
    page.evaluate(async () => {
        const rows = await (window as any).__engineClient.commentsSnapshot();
        rows.sort((a: { id: number }, b: { id: number }) => a.id - b.id);
        return rows.map((row: { text: string }) => row.text);
    });

/** Type `line` and comment its last word through Review > New Comment. */
async function commented(page: Page, line: string, comment: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(line);
    await page.keyboard.press('ControlOrMeta+Shift+ArrowLeft');
    await settle(page);
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    await page.getByPlaceholder('Comment text…').fill(comment);
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
    await expect(cardOf(page, comment)).toBeVisible();
}

/** Answer the one comment there is through its card. */
async function answer(page: Page, text: string): Promise<void> {
    await cards(page).getByRole('button', { name: 'Reply to comment' }).click();
    await page.getByPlaceholder('Reply…').fill(text);
    await cards(page).getByRole('button', { name: 'Reply', exact: true }).click();
    await expect(page.locator('.nge-cm__reply').filter({ hasText: text })).toBeVisible();
}

test.describe('a comment written here', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
        await commented(page, 'alpha beta gamma', 'Chek this');
    });

    test('is corrected with Edit and Ctrl+Enter, one step back and forth', async ({ page }) => {
        await editButton(cards(page)).click();
        await expect(box(page)).toBeFocused();
        await expect(box(page)).toHaveValue('Chek this');
        await page.keyboard.press('Home');
        await page.keyboard.press('Shift+ArrowRight');
        await page.keyboard.press('Shift+ArrowRight');
        await page.keyboard.press('Shift+ArrowRight');
        await page.keyboard.press('Shift+ArrowRight');
        await page.keyboard.type('Check');
        await page.keyboard.press('End');
        await page.keyboard.press('Enter');
        await page.keyboard.type('and the next one');
        await page.keyboard.press('ControlOrMeta+Enter');

        await expect(box(page)).toHaveCount(0);
        await expect(cards(page).locator('.nge-cm__text')).toHaveText(
            'Check this\nand the next one',
            { useInnerText: true },
        );
        expect(await texts(page)).toEqual(['Check this\nand the next one']);
        /* The keyboard goes on where it was. */
        await expect(editButton(cards(page))).toBeFocused();
        /* The text of the document is what it was. */
        expect(await documentText(page)).toBe('alpha beta gamma');

        await input(page).focus();
        await page.keyboard.press('ControlOrMeta+z');
        await expect(cards(page).locator('.nge-cm__text')).toHaveText('Chek this');
        await page.keyboard.press('ControlOrMeta+y');
        await expect(cards(page).locator('.nge-cm__text')).toContainText('and the next one');
        expect(await documentText(page)).toBe('alpha beta gamma');
    });

    test('says what it said after Escape, and after Cancel', async ({ page }) => {
        for (const leave of ['Escape', 'Cancel']) {
            await editButton(cards(page)).click();
            await expect(box(page)).toHaveValue('Chek this');
            await page.keyboard.type(', please');
            await expect(box(page)).toHaveValue('Chek this, please');
            if (leave === 'Escape') await page.keyboard.press('Escape');
            else await cards(page).getByRole('button', { name: 'Cancel' }).click();
            await expect(box(page)).toHaveCount(0);
            await expect(cards(page).locator('.nge-cm__text')).toHaveText('Chek this');
        }
        expect(await texts(page)).toEqual(['Chek this']);
        /* Nothing was changed, so one step back takes the comment itself. */
        await input(page).focus();
        await page.keyboard.press('ControlOrMeta+z');
        await expect(cards(page)).toHaveCount(0);
    });

    test('is never empty, and the same text is no step', async ({ page }) => {
        await editButton(cards(page)).click();
        await page.keyboard.press('ControlOrMeta+a');
        await page.keyboard.press('Backspace');
        await expect(cards(page).getByRole('button', { name: 'Save' })).toBeDisabled();
        await page.keyboard.press('ControlOrMeta+Enter');
        await expect(box(page)).toHaveValue('');
        await page.keyboard.type('Chek this');
        await cards(page).getByRole('button', { name: 'Save' }).click();
        await expect(box(page)).toHaveCount(0);
        await input(page).focus();
        await page.keyboard.press('ControlOrMeta+z');
        await expect(cards(page)).toHaveCount(0);
    });

    test('a reply is corrected in the same way, in Arabic too', async ({ page }) => {
        await answer(page, 'تم التعديل');
        const reply = page.locator('.nge-cm__reply');
        await editButton(reply, 'reply').click();
        await expect(box(page)).toHaveValue('تم التعديل');
        await page.keyboard.type(' اليوم');
        await page.keyboard.press('ControlOrMeta+Enter');
        await expect(reply.locator('.nge-cm__text')).toHaveText('تم التعديل اليوم');
        expect(await texts(page)).toEqual(['Chek this', 'تم التعديل اليوم']);
        const direction = await reply
            .locator('.nge-cm__text')
            .evaluate((el) => getComputedStyle(el).direction);
        expect(direction).toBe('rtl');
    });

    /* What is half written stays, whatever happens in the document meanwhile,
     * and never takes the focus from it. */
    test('a box left open keeps its words while one types in the document', async ({ page }) => {
        await answer(page, 'ok');
        await editButton(cards(page).first()).first().click();
        await page.keyboard.type(' number');
        await editButton(page.locator('.nge-cm__reply'), 'reply').click();
        await page.keyboard.type(' for me');
        await expect(box(page)).toHaveCount(2);

        await input(page).focus();
        await page.keyboard.press('ControlOrMeta+End');
        await page.keyboard.type(' delta');
        expect(await documentText(page)).toBe('alpha beta gamma delta');
        await expect(box(page).first()).toHaveValue('Chek this number');
        await expect(box(page).last()).toHaveValue('ok for me');
        await box(page).first().press('ControlOrMeta+Enter');
        await box(page).last().press('ControlOrMeta+Enter');
        await expect(box(page)).toHaveCount(0);
        expect(await texts(page)).toEqual(['Chek this number', 'ok for me']);
    });

    /* Issue #1166 - a comment has its own number: it can be answered and
     * corrected from an open header, which stays open. */
    test('is answered and corrected while a header is open', async ({ page }) => {
        await (await ribbonTool(page, 'Insert', 'Edit header')).click();
        await page.keyboard.type('Head');
        await settle(page);
        await answer(page, 'ok');
        await editButton(cards(page).first()).first().click();
        await page.keyboard.type(' now');
        await page.keyboard.press('ControlOrMeta+Enter');
        await expect(cards(page).locator('.nge-cm__text').first()).toHaveText('Chek this now');
        expect(await texts(page)).toEqual(['Chek this now', 'ok']);
        /* Still in the header. */
        await input(page).focus();
        await page.keyboard.type('er');
        await settle(page);
        expect(await documentText(page)).toBe('Header');
    });
});

const COMMENTS =
    '<w:comment w:id="0" w:author="Ann" w:date="2026-01-01T09:00:00Z" w:initials="A">' +
    '<w:p w14:paraId="0000000A" w14:textId="77777777"><w:r><w:t>First paragraph.</w:t></w:r></w:p>' +
    '<w:p w14:paraId="0000000B" w14:textId="77777777"><w:r><w:t xml:space="preserve">Please </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>chekc</w:t></w:r><w:r><w:t xml:space="preserve"> the total.</w:t></w:r></w:p></w:comment>' +
    '<w:comment w:id="1" w:author="Bob" w:date="2026-01-02T09:00:00Z"><w:p w14:paraId="0000000C" w14:textId="77777777"><w:r><w:t>Another one.</w:t></w:r></w:p></w:comment>';
const ROWS =
    '<w15:commentEx w15:paraId="0000000B" w15:done="1"/><w15:commentEx w15:paraId="0000000C" w15:done="0"/>';

test('in a file of Word only the corrected word changes', async ({ page }) => {
    await boot(page);
    await openThroughFileMenu(page, commentedDocx(2, COMMENTS, ROWS));
    const card = cardOf(page, 'First paragraph.');
    await expect(card).toHaveClass(/nge-cm__card--resolved/);
    await editButton(card).click();
    await expect(box(page)).toHaveValue('First paragraph.\nPlease chekc the total.');
    await box(page).fill('First paragraph.\nPlease check the total.');
    await box(page).press('ControlOrMeta+Enter');
    await expect(box(page)).toHaveCount(0);

    let saved = await saveFile(page);
    const fixed = commentsXml(COMMENTS.replace('chekc', 'check'));
    expect(partXml(saved, 'word/comments.xml')).toBe(fixed);
    expect(partXml(saved, 'word/commentsExtended.xml')).toBe(extendedXml(ROWS));

    /* Reopened: open again in the file, and after opening it anew. */
    await card.getByRole('button', { name: 'Reopen comment' }).click();
    await expect(card).not.toHaveClass(/nge-cm__card--resolved/);
    saved = await saveFile(page);
    expect(partXml(saved, 'word/comments.xml')).toBe(fixed);
    expect(partXml(saved, 'word/commentsExtended.xml')).toBe(
        extendedXml(ROWS.replace('done="1"', 'done="0"')),
    );
    await openThroughFileMenu(page, saved);
    await expect(cardOf(page, 'Please check the total.')).toBeVisible();
    await expect(page.locator('.nge-cm__card--resolved')).toHaveCount(0);
});

test('a read-only document says why a comment cannot be corrected, a comments-only one lets it', async ({
    page,
}) => {
    await boot(page);
    const open = (mode: 'readOnly' | 'comments') =>
        openThroughFileMenu(page, commentedDocx(2, COMMENTS, ROWS, protectionSettingsXml(mode)));
    await open('readOnly');
    const edit = editButton(cardOf(page, 'Another one.'));
    await expect(edit).toBeDisabled();
    await expect(edit).toHaveAttribute('title', /read-only/i);
    await open('comments');
    await expect(edit).toBeEnabled();
    await edit.click();
    await page.keyboard.type(' And more.');
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(cardOf(page, 'Another one. And more.')).toBeVisible();
});
