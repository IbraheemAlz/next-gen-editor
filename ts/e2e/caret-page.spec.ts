/* Issue #850 - "Page 3 of 12" in the status bar names the page of the CARET,
 * always, as in Word for the web (measured 2026-12-25): with two pages in the
 * window and with that page scrolled out of it. Scrolling alone changes
 * nothing. Real keys, real mouse. */
import { test, expect, type Page } from '@playwright/test';
import { bandBox, pageCard } from './helpers/bands';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, scrollViewportTo, settle, viewAtRest, viewportScroll } from './helpers/editor';
import { block, caretRectAt, openDocx, p } from './helpers/tables';

test.use({ viewport: { width: 1280, height: 1000 } });

const counter = (page: Page) => page.getByRole('button', { name: /Go to page$/ });

/** `count` pages of three lines each. */
const pages = (count: number): Uint8Array =>
    storedDocx(
        documentXml(
            Array.from({ length: count }, (_, i) =>
                [
                    p(`Chapter ${i + 1}`, i === 0 ? '' : '<w:pageBreakBefore/>'),
                    p(`Text of chapter ${i + 1}`),
                    p(`End ${i + 1}`),
                ].join(''),
            ).join(''),
        ),
    );

async function open(page: Page, count: number): Promise<void> {
    await boot(page);
    await openDocx(page, 'report.docx', pages(count));
    await expect(counter(page)).toHaveText(new RegExp(`^Page 1 of \\d+\\+?$`));
    await page.mouse.move(640, 600);
}

/** Turn the wheel over the page until the view stands at `end`. */
async function wheelTo(page: Page, end: 'top' | 'bottom'): Promise<void> {
    for (;;) {
        await page.mouse.wheel(0, end === 'top' ? -4000 : 4000);
        await viewAtRest(page);
        const { scrollTop, clientHeight, scrollHeight } = await viewportScroll(page);
        if (end === 'top' ? scrollTop === 0 : scrollTop + clientHeight > scrollHeight - 2) return;
    }
}

/** Client px of the first line of page `n`, with the page's top `under` px
 *  below the top of the view. */
async function firstLine(page: Page, n: number, under: number): Promise<{ x: number; y: number }> {
    const view = (await page.locator('.editor-viewport').boundingBox())!;
    const card = await pageCard(page, n - 1);
    const { scrollTop } = await viewportScroll(page);
    await scrollViewportTo(page, Math.round(scrollTop + card.top - view.y - under));
    const now = await pageCard(page, n - 1);
    return { x: now.left + 130, y: now.top + 106 };
}

/** Every text the counter shows from now on. */
async function watched(page: Page): Promise<() => Promise<string[]>> {
    await counter(page).evaluate((button) => {
        const seen: string[] = [];
        Object.assign(window, { counted: seen });
        const look = () => seen.push(button.textContent ?? '');
        new MutationObserver(look).observe(button, {
            childList: true,
            characterData: true,
            subtree: true,
        });
    });
    return () => page.evaluate(() => (window as unknown as { counted: string[] }).counted);
}

test('scrolling alone never changes it; keys, a click and Find do', async ({ page }) => {
    await open(page, 30);
    await wheelTo(page, 'bottom');
    await expect(counter(page)).toHaveText('Page 1 of 30');

    await page.keyboard.press('Control+End');
    await viewAtRest(page);
    await expect(counter(page)).toHaveText('Page 30 of 30');
    await wheelTo(page, 'top');
    await expect(counter(page)).toHaveText('Page 30 of 30');
    /* Typing goes on where the caret is, and the view goes back there. */
    await page.keyboard.type('x');
    await viewAtRest(page);
    await expect(counter(page)).toHaveText('Page 30 of 30');
    expect((await viewportScroll(page)).scrollTop).toBeGreaterThan(10_000);

    const on12 = await firstLine(page, 12, 100);
    await expect(counter(page)).toHaveText('Page 30 of 30');
    await page.mouse.click(on12.x, on12.y);
    await settle(page);
    await expect(counter(page)).toHaveText('Page 12 of 30');

    await page.keyboard.press('Control+f');
    await page.keyboard.type('Text of chapter 20');
    await expect(page.locator('.nge-navigation__count')).toContainText('Result 1 of 1');
    await expect(counter(page)).toHaveText('Page 20 of 30');
    /* Undo goes to what it takes back: the letter on the last page. */
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+z');
    await settle(page);
    await expect(counter(page)).toHaveText('Page 30 of 30');
});

test("with two pages in the window it is the caret's, however little shows of it", async ({
    page,
}) => {
    await open(page, 2);
    const { height } = (await page.locator('.editor-viewport').boundingBox())!;
    const on2 = await firstLine(page, 2, Math.round(height) - 130);
    await page.mouse.click(on2.x, on2.y);
    await page.keyboard.type('x');
    await viewAtRest(page);
    await expect(counter(page)).toHaveText('Page 2 of 2');
    await wheelTo(page, 'top');
    await expect(counter(page)).toHaveText('Page 2 of 2');

    const on1 = await firstLine(page, 1, 20);
    await page.mouse.click(on1.x, on1.y);
    await wheelTo(page, 'bottom');
    await expect(counter(page)).toHaveText('Page 1 of 2');
});

test('Enter at the end of a page takes it along, Undo brings it back', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'lines.docx', storedDocx(documentXml(p('Line').repeat(25))));
    await page.keyboard.press('Control+End');
    await settle(page);
    await expect(counter(page)).toHaveText('Page 1 of 1');
    const second = page.locator('.editor-page').nth(1);
    for (let i = 0; i < 30 && (await second.locator('.caret').count()) === 0; i++) {
        await expect(counter(page)).toHaveText('Page 1 of 1');
        await page.keyboard.press('Enter');
        await settle(page);
    }
    await expect(second.locator('.caret')).toHaveCount(1);
    await expect(counter(page)).toHaveText('Page 2 of 2');
    await page.keyboard.press('Control+z');
    await settle(page);
    await expect(counter(page)).toHaveText('Page 1 of 1');
});

test('in a header or footer it is the page whose band is open', async ({ page }) => {
    await open(page, 5);
    await firstLine(page, 3, 200);
    const card = await pageCard(page, 2);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
    await bandBox(page, 2, false);
    await page.keyboard.type('Title');
    await settle(page);
    await expect(counter(page)).toHaveText(/^Page 3 of /);
    await wheelTo(page, 'top');
    await expect(counter(page)).toHaveText(/^Page 3 of /);
    /* The first click of the two has put the caret of the text on that page. */
    await page.keyboard.press('Escape');
    await settle(page);
    await expect(page.locator('.story-band')).toHaveCount(0);
    await expect(counter(page)).toHaveText(/^Page 3 of /);
    await page.keyboard.press('Control+Home');
    await settle(page);
    await expect(counter(page)).toHaveText(/^Page 1 of /);
});

test('a zoom and a jump past the pages laid out never show another number on the way', async ({
    page,
}) => {
    await open(page, 60);
    const seen = await watched(page);
    await counter(page).click();
    await page.keyboard.type('45');
    await page.keyboard.press('Enter');
    await viewAtRest(page);
    await expect(counter(page)).toHaveText(/^Page 45 of /);
    const zoom = page.locator('.nge-zoom');
    for (const name of ['Zoom out', 'Zoom out', 'Zoom out', 'Zoom in', 'Zoom in', 'Zoom in', 'Zoom in']) {
        await zoom.getByRole('button', { name }).click();
        await viewAtRest(page);
    }
    /* The pages of the way are counted, no page is named that is not the caret's. */
    const others = (await seen()).filter((text) => !/^Page (1|45) of /.test(text));
    expect(others).toEqual([]);
    expect(await caretRectAt(page, block(44 * 3), 0)).toBeTruthy();
    await expect(counter(page)).toHaveText(/^Page 45 of /);
});
