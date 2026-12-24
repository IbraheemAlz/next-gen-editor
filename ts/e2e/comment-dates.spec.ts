import { test, expect, type Page } from '@playwright/test';
import { commentedDocx } from './helpers/comment-docx';
import { boot, ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { openThroughFileMenu, partXml } from './helpers/review';

/* Issues #1201 / #1211 - the date of a comment is the clock its author looked
 * at, as Word writes it, wherever the reader is; a comment without one shows
 * nothing. */

const dateOf = (page: Page, text: string) =>
    page.locator('.nge-cm__card').filter({ hasText: text }).locator('.nge-cm__date').first();

const comment = (id: number, date: string, text: string) =>
    `<w:comment w:id="${id}" w:author="Ann"${date}><w:p><w:r><w:t>${text}</w:t></w:r></w:p></w:comment>`;

for (const timezoneId of ['America/Los_Angeles', 'Asia/Riyadh', 'Pacific/Auckland']) {
    test.describe(`in ${timezoneId}`, () => {
        test.use({ timezoneId, locale: 'en-US' });

        test('the date of a file stands as the file has it', async ({ page }) => {
            await boot(page);
            const comments =
                comment(0, ' w:date="2026-12-24T22:00:00Z"', 'Late') +
                comment(1, ' w:date="2026-12-24T01:00:00Z"', 'Early') +
                comment(2, '', 'Undated');
            await openThroughFileMenu(page, commentedDocx(3, comments, ''));
            await expect(dateOf(page, 'Late')).toHaveText('Dec 24, 2026');
            await expect(dateOf(page, 'Early')).toHaveText('Dec 24, 2026');
            await expect(dateOf(page, 'Undated')).toHaveText('');
        });

        test('a comment made here has the hour of this clock', async ({ page }) => {
            await boot(page);
            await page.locator('textarea[data-nge-hidden-input]').focus();
            await page.keyboard.press('ControlOrMeta+a');
            await page.keyboard.type('alpha');
            await page.keyboard.press('ControlOrMeta+a');
            await settle(page);
            /** The page's own clock, as Word would write it. */
            const clock = () =>
                page.evaluate(() => {
                    const now = new Date();
                    const local = now.getTime() - now.getTimezoneOffset() * 60_000;
                    return new Date(local).toISOString().replace(/\.\d+Z$/, 'Z');
                });
            const before = await clock();
            await (await ribbonTool(page, 'Review', 'New comment')).click();
            await page.getByPlaceholder('Comment text…').fill('Now');
            await page.getByRole('button', { name: 'Comment', exact: true }).click();
            await expect(dateOf(page, 'Now')).not.toHaveText('');
            const after = await clock();
            const xml = partXml(await saveFile(page), 'word/comments.xml');
            const date = /w:date="([^"]*)"/.exec(xml)?.[1] ?? '';
            expect(date).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/);
            expect([before <= date, date <= after], `${before} ${date} ${after}`).toEqual([
                true,
                true,
            ]);
            const shown = await page.evaluate(
                () => new Date().toLocaleDateString('en-US', { dateStyle: 'medium' }),
            );
            await expect(dateOf(page, 'Now')).toHaveText(shown);
        });
    });
}
