import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import {
    decide,
    openThroughFileMenu,
    reviewRows,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';

/* Issue #960 - the review panes list the document in the window. Their buttons
 * name a change or a comment by its number, and the next document has that
 * number too (a later version of the same file, any file with one comment): a
 * row of the last document must be gone in the very task that brings the new
 * one. */

const REJECT = '.nge-tc__row button[aria-label="Reject revision"]';
const DELETE = '.nge-cm__card button[aria-label="Delete comment"]';

/** A paragraph with a word that Ann inserted, then plain `lines`. */
const inserted = (word: string, ...lines: string[]) =>
    storedDocx(
        documentXml(
            '<w:p><w:ins w:id="1" w:author="Ann" w:date="2026-03-01T00:00:00Z">' +
                `<w:r><w:t>${word}</w:t></w:r></w:ins></w:p>` +
                lines.map((line) => `<w:p><w:r><w:t>${line}</w:t></w:r></w:p>`).join(''),
        ),
    );

/** Press the first button `selector` finds in the task that says another
 *  document is there, as a click that was already on its way does. */
const pressWithTheNextDocument = (page: Page, selector: string): Promise<void> =>
    page.evaluate((selector) => {
        const off = (window as any).__engineClient.subscribe((evt: { type: string }) => {
            if (evt.type !== 'DOCUMENT_LOADED') return;
            off();
            document.querySelector<HTMLButtonElement>(selector)?.click();
        });
    }, selector);

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

async function newDocument(page: Page): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^New/ }).click();
    await expect.poll(() => documentText(page)).toBe('');
}

test('File > Open: no Reject of the last document’s row reaches the new one', async ({ page }) => {
    await boot(page);
    await openThroughFileMenu(page, inserted('Word', 'version 1'));
    await expect(reviewRows(page)).toContainText('Ann');

    await pressWithTheNextDocument(page, REJECT);
    await openThroughFileMenu(page, inserted('Word', 'version 2'));
    await settle(page);
    expect(await documentText(page), 'the change nobody decided').toBe('Word\nversion 2');
    await expect(reviewRows(page)).toHaveCount(1);

    /* The new document's own row works. */
    await decide(reviewRows(page).first(), 'Reject');
    await expect.poll(() => documentText(page)).toBe('\nversion 2');
    /* Nothing is left to decide: the column that came by itself goes (#863). */
    await expect(reviewRows(page)).toHaveCount(0);
    await expect(page.locator('.nge-tc')).toBeHidden();

    /* File > New: the pane is empty, and says so. */
    await openThroughFileMenu(page, inserted('Word'));
    await expect(reviewRows(page)).toHaveCount(1);
    await newDocument(page);
    await expect(reviewRows(page)).toHaveCount(0);
    await expect(page.locator('.nge-tc__count')).toHaveText('0');
});

test('File > Open: no Delete of the last document’s comment reaches the new one', async ({
    page,
}) => {
    await boot(page);
    /* Two files, each with one comment, made as a user makes them. */
    const files: Buffer[] = [];
    for (const word of ['One', 'Two']) {
        await newDocument(page);
        await input(page).focus();
        await page.keyboard.type(word);
        await page.keyboard.press('ControlOrMeta+a');
        await settle(page);
        await (await ribbonTool(page, 'Review', 'New comment')).click();
        await page.getByPlaceholder('Comment text…').fill(`About ${word}`);
        await page.getByRole('button', { name: 'Comment', exact: true }).click();
        await expect(page.locator('.nge-cm__card')).toContainText(`About ${word}`);
        files.push(await saveThroughFileMenu(page));
        await expect
            .poll(() => page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges))
            .toBe(false);
    }
    const cards = page.locator('.nge-cm__card');
    await openThroughFileMenu(page, files[0]!);
    await expect(cards).toContainText('About One');
    await cards.getByRole('button', { name: 'Reply to comment' }).click();
    await cards.getByPlaceholder('Reply…').fill('An answer to One');

    await pressWithTheNextDocument(page, DELETE);
    await openThroughFileMenu(page, files[1]!);
    await settle(page);
    await expect(cards).toHaveCount(1);
    await expect(cards).toContainText('About Two');
    await expect(cards.getByPlaceholder('Reply…'), 'the answer was to another comment').toHaveCount(0);
});

test('a change that is gone when Reject arrives: nothing happens, and the page says so once', async ({
    page,
}) => {
    await boot(page);
    await newDocument(page);
    await setTracking(page, true);
    await input(page).focus();
    await page.keyboard.type('Gone');
    await expect(reviewRows(page)).toHaveCount(1);
    /* Undo takes the change back, and the click is on its row before the
       pane has heard of it. */
    await burst(page, [{ key: 'z', code: 'KeyZ', ctrl: true }, { click: REJECT }]);
    await expect(page.locator('.nge-toast__message')).toContainText('no longer exists');
    expect(await page.locator('.nge-fm__error').count()).toBe(0);
    expect(await documentText(page)).toBe('');
    await expect(reviewRows(page)).toHaveCount(0);
});

test('a double click on Reject is one Reject', async ({ page }) => {
    await boot(page);
    await openThroughFileMenu(page, inserted('Out', 'stays'));
    await expect(reviewRows(page)).toHaveCount(1);
    await burst(page, [{ click: REJECT }, { click: REJECT }]);
    await expect.poll(() => documentText(page)).toBe('\nstays');
    await settle(page);
    /* Now, not "within five seconds": a message goes by itself. */
    expect(await page.locator('.nge-toast__message').count()).toBe(0);
});
