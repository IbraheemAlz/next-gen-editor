import { test, expect } from '@playwright/test';
import { boot, documentText, ribbonTool } from './helpers/editor';
import { cards } from './helpers/comments';
import { commentedDocx } from './helpers/comment-docx';
import { openThroughFileMenu } from './helpers/review';

/* Issue #1282 — a document is laid out a few pages ahead of the window. The
 * card of a comment further down did nothing: the page stood still, and the
 * caret was drawn in the first line. */

const COUNT = 200;
/* The list of 200 comments first, then the pages down to there. */
const FAR = { timeout: 30_000 };
const comments = Array.from(
    { length: COUNT },
    (_, id) =>
        `<w:comment w:id="${id}" w:author="Ann Example" w:date="2026-12-05T09:00:00Z">` +
        `<w:p><w:r><w:t>About line ${id}</w:t></w:r></w:p></w:comment>`,
).join('');

test('a comment far below is shown, from its card and with Next comment', async ({ page }) => {
    await boot(page);
    await openThroughFileMenu(page, commentedDocx(COUNT, comments, ''));
    await expect(cards(page)).toHaveCount(COUNT);
    const text = (id: number) => page.locator(`.nge-comment-highlight[data-comment-id="${id}"]`);

    await cards(page).nth(150).getByRole('button', { name: 'Go to comment' }).click();
    await expect(text(150)).toBeInViewport(FAR);
    await expect(page.locator('.caret')).toBeInViewport();
    await page.keyboard.type('new ');
    await expect.poll(() => documentText(page)).toContain('text 149\nnew text 150\ntext 151');

    await page.locator('.nge-cm__card[data-comment-id="180"]').click();
    await expect(text(180)).toBeInViewport(FAR);
    await (await ribbonTool(page, 'Review', 'Next comment')).click();
    await expect(text(181)).toBeInViewport(FAR);
});
