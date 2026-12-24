import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { prints, recordPrints } from './helpers/print';

/* Issue #1025 - a PDF waits for the fonts its document asked for, and says so:
 * an emoji file is 2 MB, and on a slow line the menu closed and nothing
 * happened. The face is held back by a route handler. */

const waiting = (page: Page, what: 'export' | 'print') =>
    page.locator(`.nge-fm__${what}`).getByText('Waiting for a font this document uses.');
const notice = (page: Page) => page.locator('[data-kind="export-notes"]');

/** An editor with an emoji in it whose font does not arrive before the
 *  returned function is called. */
async function emojiWithoutItsFont(page: Page): Promise<() => Promise<void>> {
    let send = () => {};
    const held = new Promise<void>((resolve) => (send = resolve));
    await page.route('**/NotoColorEmoji-1.ttf', async (route) => {
        await held;
        await route.continue();
    });
    const asked = page.waitForRequest('**/NotoColorEmoji-1.ttf');
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.insertText('Hi \u{1F600}');
    await asked;
    return async () => {
        send();
        await page.evaluate(() => (window as any).__fontRegistry.settled());
        await settle(page);
    };
}

async function exportPdf(page: Page): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Export/ }).click();
    await page.getByRole('menuitem', { name: /^PDF…/ }).click();
    await page.getByRole('menuitem', { name: /PDF\/A-2u/ }).click();
}

/** Every file handed over from now on. */
function downloads(page: Page): string[] {
    const names: string[] = [];
    page.on('download', (d) => names.push(d.suggestedFilename()));
    return names;
}

test('an export says that it waits for a font, and goes on when the font is there', async ({
    page,
}) => {
    const files = downloads(page);
    const fontArrives = await emojiWithoutItsFont(page);
    await exportPdf(page);
    await expect(waiting(page, 'export')).toBeVisible();
    expect(files).toEqual([]);
    const file = page.waitForEvent('download');
    await fontArrives();
    await file;
    await expect(waiting(page, 'export')).toHaveCount(0);
    await settle(page);
    await expect(notice(page), 'nothing is missing').toHaveCount(0);
    expect(files).toEqual(['document.pdf']);
});

test('"Export now" makes the PDF at once, and the notice names what is not in it', async ({
    page,
}) => {
    const fontArrives = await emojiWithoutItsFont(page);
    await exportPdf(page);
    const file = page.waitForEvent('download');
    await page.getByRole('button', { name: 'Export now' }).click();
    await file;
    await expect(waiting(page, 'export')).toHaveCount(0);
    await expect(notice(page)).toContainText(
        '1 character is in none of the fonts that are loaded: \u{1F600}',
    );
    /* With its font, the next one is complete. */
    await fontArrives();
    const complete = page.waitForEvent('download');
    await exportPdf(page);
    await complete;
    await expect(notice(page)).toHaveCount(0);
});

test('"Cancel" makes no PDF, not when the font arrives either', async ({ page }) => {
    const files = downloads(page);
    const fontArrives = await emojiWithoutItsFont(page);
    await exportPdf(page);
    await page.locator('.nge-fm__export').getByRole('button', { name: 'Cancel' }).click();
    await expect(waiting(page, 'export')).toHaveCount(0);
    await fontArrives();
    await settle(page);
    expect(files).toEqual([]);
    const file = page.waitForEvent('download');
    await exportPdf(page);
    await file;
    expect(files, 'the cancelled one did not come after all').toHaveLength(1);
});

test('a print waits the same way, with the same words and answers', async ({ page }) => {
    await recordPrints(page);
    await emojiWithoutItsFont(page);
    await page.keyboard.press('ControlOrMeta+p');
    await expect(waiting(page, 'print')).toBeVisible();
    await page.locator('.nge-fm__print').getByRole('button', { name: 'Cancel' }).click();
    await expect(page.locator('.nge-fm__print')).toHaveText('');
    expect((await prints(page)).frames).toBe(0);
    await page.keyboard.press('ControlOrMeta+p');
    await page.getByRole('button', { name: 'Print now' }).click();
    await expect.poll(async () => (await prints(page)).frames).toBe(1);
    await expect(waiting(page, 'print')).toHaveCount(0);
});
