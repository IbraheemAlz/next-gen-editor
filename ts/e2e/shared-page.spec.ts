import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openDocx, p } from './helpers/tables';

/* Issue #1003 - two sections on one page (a continuous section break): each
 * keeps its own side margins there, and the caret, a click and what is typed
 * follow them. By mouse and keyboard, in A4 at 96 px to the inch. */

const INPUT = 'textarea[data-nge-hidden-input]';
const INCH = 96;

/** Type `lines` in place of what the start page holds. */
async function type(page: Page, ...lines: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+a');
    for (const [i, line] of lines.entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(line);
    }
    await settle(page);
}

async function pick(page: Page, menu: string, item: RegExp): Promise<void> {
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: menu, exact: true }).click();
    await page.getByRole('menu').locator('button').filter({ hasText: item }).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

const caret = (page: Page): Promise<{ page: number; x: number; y: number }> =>
    page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret')!;
        return {
            page: Number(el.closest<HTMLElement>('.editor-page')!.dataset.pageIndex),
            x: parseFloat(el.style.left),
            y: parseFloat(el.style.top),
        };
    });

async function clickAt(page: Page, x: number, y: number): Promise<void> {
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(card.x + x, card.y + y);
    await settle(page);
}

test('a continuous section takes its own margins on the page it shares', async ({ page }) => {
    await boot(page);
    await type(page, 'First part', 'Second part');
    await page.keyboard.press('Home');
    await pick(page, 'Insert break', /Continuous/);
    await pick(page, 'Margins', /^Wide/);

    /* Still one page; the second part moved in, the first did not. */
    await expect(page.locator('.editor-page')).toHaveCount(1);
    const second = await caret(page);
    expect(second.x).toBeCloseTo(2 * INCH, 0);
    await page.keyboard.press('Control+Home');
    await settle(page);
    const first = await caret(page);
    expect(first.x).toBeCloseTo(INCH, 0);

    /* A click beside a line lands in the section under it. */
    await clickAt(page, INCH + 20, second.y + 8);
    expect(await caret(page)).toMatchObject({ x: second.x, y: second.y });
    await page.keyboard.type('2 ');
    await clickAt(page, 20, first.y + 8);
    expect(await caret(page)).toMatchObject({ x: first.x, y: first.y });
    await page.keyboard.type('1 ');
    await settle(page);
    /* The break stands in a paragraph of its own. */
    expect(await documentText(page)).toBe('1 First part\n\n2 Second part');
});

test('both columns start below the title', async ({ page }) => {
    const size =
        '<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" ' +
        'w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>';
    const body =
        p('Title', `<w:sectPr>${size}</w:sectPr>`) +
        Array.from({ length: 70 }, (_, i) => p(`line ${i + 1}`)).join('') +
        `<w:sectPr><w:type w:val="continuous"/>${size}<w:cols w:num="2" w:space="720"/></w:sectPr>`;
    await boot(page);
    await openDocx(page, 'columns.docx', storedDocx(documentXml(body)));
    await expect(page.locator('.a11y-mirror')).toContainText('line 70');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    const title = await caret(page);
    await page.keyboard.press('ArrowDown');
    await settle(page);
    const left = await caret(page);
    expect(left.y).toBeGreaterThan(title.y + 10);
    /* A click into the second column, level with the first one's first line. */
    await clickAt(page, 4.5 * INCH + 1, left.y + 8);
    const right = await caret(page);
    expect(right.x).toBeCloseTo(4.5 * INCH, 0);
    expect(right.y).toBeCloseTo(left.y, 0);
    /* Up from there goes to the foot of the first column (epic #555, row 40). */
    await page.keyboard.press('ArrowUp');
    await settle(page);
    const foot = await caret(page);
    expect(foot.x).toBeCloseTo(INCH, 0);
    expect(foot.y).toBeGreaterThan(left.y + 10);
    /* Above the columns stands the title, not a line printed over it. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await settle(page);
    expect(await caret(page)).toMatchObject({ x: left.x, y: left.y });
    await page.keyboard.press('ArrowUp');
    await settle(page);
    expect((await caret(page)).y).toBeCloseTo(title.y, 0);
});
