/* Issue #1156 - the recovery bar says which document it kept: by its first
 * words, in their own direction. */
import { expect, test, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { eventLog } from './helpers/event-log';

const BAR = '.nge-recovery-banner[data-kinds~="previous-session"]';

/** Types paragraphs as a user does; all is selected when this is back. */
async function write(page: Page, ...paragraphs: string[]): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 40, y: 40 } });
    for (const [i, text] of paragraphs.entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(text);
    }
    await expect.poll(() => documentText(page)).toContain(paragraphs.at(-1));
}

/** Leaves without a save, as soon as the log has these first words; back when
 *  the next page is ready. */
async function reload(page: Page, noted: string): Promise<void> {
    await expect.poll(async () => (await eventLog(page)).firstWords).toBe(noted);
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
}

/** 60 characters at most, cut between words. */
const MINUTES = 'Minutes of the meeting on the new library and its many open…';

test('two kept documents are listed by their first words', async ({ page }) => {
    test.setTimeout(90_000);
    page.on('dialog', (d) => void d.accept());
    await boot(page);
    await write(page, 'Minutes of the meeting on the new library and its many open questions');
    await reload(page, MINUTES);

    const kept = page.locator(`${BAR} .nge-recovery-banner__choices`);
    await expect(kept).toHaveCount(1);
    await expect(kept, 'the only one is named too').toHaveAccessibleName(
        /^Minutes of the meeting/,
    );

    await write(page, 'محضر اجتماع المكتبة', 'Second paragraph');
    await reload(page, 'محضر اجتماع المكتبة');

    await expect(kept).toHaveCount(2);
    const words = kept.locator('.nge-kept-document__words');
    await expect(words).toHaveText(['محضر اجتماع المكتبة', MINUTES]);
    await expect(words.nth(0)).toHaveCSS('direction', 'rtl');
    await expect(words.nth(1)).toHaveCSS('direction', 'ltr');
    await expect(kept.nth(1)).toContainText(/Last edit .+ · \d+ edits/);

    await kept.nth(1).getByRole('button', { name: 'Recover' }).click();
    await expect
        .poll(() => documentText(page).catch(() => ''), { timeout: 30_000 })
        .toContain('Minutes of the meeting');
});

test('the words follow the document, and one without text says so', async ({ page }) => {
    test.setTimeout(90_000);
    page.on('dialog', (d) => void d.accept());
    await boot(page);
    await write(page, 'A draft');
    await page.keyboard.type('The report');
    await expect.poll(() => documentText(page)).toContain('The report');
    await reload(page, 'The report');
    await expect(page.locator('.nge-kept-document')).toHaveText('The report');

    await write(page, 'x');
    await page.keyboard.press('Backspace');
    await expect.poll(() => documentText(page)).toBe('');
    await reload(page, '');
    await expect(page.locator('.nge-kept-document').first()).toContainText(
        'A document without text',
    );
});
