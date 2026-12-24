import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';

/* Issue #722 - the footnotes of a page with two columns stand in two columns:
 * the second note beside the first one, and a click in either column edits the
 * note that is there. By mouse and keyboard on the start page. */

const INPUT = 'textarea[data-nge-hidden-input]';
const INCH = 96;
/** The left edge of the second column: A4 with margins of an inch, two columns
 *  half an inch apart. */
const SECOND = 794 / 2 + INCH / 4;

async function pick(page: Page, menu: string, item: RegExp): Promise<void> {
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: menu, exact: true }).click();
    await page.getByRole('menu').locator('button').filter({ hasText: item }).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

const caret = (page: Page): Promise<{ x: number; y: number; h: number }> =>
    page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret')!;
        const { left, top, height } = el.style;
        return { x: parseFloat(left), y: parseFloat(top), h: parseFloat(height) };
    });

/** A footnote at the caret with `text` in it. The caret stays in the note. */
async function addNote(page: Page, text: string): Promise<void> {
    await openTab(page, 'References');
    await page.getByRole('button', { name: 'Insert footnote' }).click();
    await expect(page.getByRole('button', { name: 'Close footnote editing' })).toBeVisible();
    await page.locator(INPUT).focus();
    await page.keyboard.type(text);
    await settle(page);
}

async function closeNote(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'Close footnote editing' }).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

test('two notes under two columns stand beside each other', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('Some text');
    await settle(page);
    await pick(page, 'Columns', /^Two/);

    await addNote(page, 'first');
    const first = await caret(page);
    expect(first.x).toBeGreaterThan(INCH);
    expect(first.x).toBeLessThan(SECOND);
    await closeNote(page);
    await page.keyboard.press('Control+End');
    await addNote(page, 'second');
    const second = await caret(page);
    expect(second.x).toBeGreaterThan(SECOND);
    /* Beside the first one, which did not move up: the band is as high as it
     * was. */
    expect(second.y).toBeCloseTo(first.y, 0);

    /* A click behind the first note's text, then one behind the second's. */
    const click = async (x: number): Promise<void> => {
        const card = (await page.locator('.editor-page').first().boundingBox())!;
        await page.mouse.click(card.x + x, card.y + first.y + first.h / 2);
        await settle(page);
    };
    await click(first.x + 20);
    expect((await caret(page)).x).toBeCloseTo(first.x, 0);
    await page.keyboard.type(' note');
    await settle(page);
    await click(second.x + 20);
    expect((await caret(page)).x).toBeCloseTo(second.x, 0);
    await page.keyboard.type(' note');
    await settle(page);
    const notes = page.locator('.a11y-mirror > [role="doc-footnote"]');
    await expect(notes.nth(0)).toContainText('first note');
    await expect(notes.nth(1)).toContainText('second note');
});
