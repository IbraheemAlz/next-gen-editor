import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';

/* Issue #1056 - two columns that end on their page are even: a paragraph is cut
 * at the line in the middle, and a click, the caret and the arrow keys reach
 * both parts of it. By mouse and keyboard on the start page. */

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

test('a paragraph over two even columns is one paragraph to the user', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+a');
    const words = Array.from({ length: 60 }, (_, i) => `word${String(i).padStart(3, '0')}`);
    await page.keyboard.insertText(words.join(' '));
    await settle(page);
    /* The columns end here; what follows is a section of its own. */
    await pick(page, 'Insert break', /Continuous/);
    await page.keyboard.press('Control+Home');
    await settle(page);
    await pick(page, 'Columns', /^Two/);

    /* The first line of the paragraph, and its last: the other column, level. */
    await page.keyboard.press('Control+Home');
    await settle(page);
    const start = await caret(page);
    expect(start.x).toBeCloseTo(INCH, 0);
    await page.keyboard.press('Control+ArrowDown');
    await page.keyboard.press('ArrowLeft');
    await settle(page);
    const end = await caret(page);
    expect(end.x).toBeGreaterThan(SECOND);

    /* A click on the first line of the second column, scrolled into view. */
    await page.keyboard.press('Control+Home');
    await settle(page);
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(card.x + SECOND + 2, card.y + start.y + start.h / 2);
    await settle(page);
    const top = await caret(page);
    expect(top.y).toBeCloseTo(start.y, 0);
    expect(Math.abs(top.x - SECOND)).toBeLessThan(6);
    await page.keyboard.type('HERE ');
    await settle(page);
    const text = (await documentText(page)).split('\n')[0]!;
    const at = text.split(' ').indexOf('HERE');
    /* In the middle of the text, whichever column width the page gives. */
    expect(at).toBeGreaterThan(25);
    expect(at).toBeLessThan(40);
    /* The rest is as it was typed. */
    expect(text.replace('HERE ', '')).toBe(words.join(' '));
});
