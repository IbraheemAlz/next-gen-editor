/* Issue #1477 - Page Down and Page Up take the WINDOW along by its height, as
 * Word for the web does: one reads on where one stopped, and the caret keeps its
 * height in it. Before, the page moved only as far as it took to see the caret:
 * a quarter of a window at the first Page Down, next to nothing at the first
 * Page Up behind it. Ctrl+Home shows the upper edge of the first page. Real
 * keys. */
import { test, expect, type Page } from '@playwright/test';
import { boot, burst, viewAtRest, viewportScroll } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openDocx, p } from './helpers/tables';

test.use({ viewport: { width: 1280, height: 860 } });

const LINES = 260;
/** A caret at the edge of the window stands this far inside
 *  (`CARET_REVEAL_MARGIN_PX`). */
const MARGIN = 32;
/** The empty strip between the last line of a page and the first of the next. */
const BETWEEN_PAGES = 240;
const LANGUAGES = {
    English: { line: (n: number) => `Line ${n} of the text`, props: '' },
    Arabic: { line: (n: number) => `سطر ${n} من النص`, props: '<w:bidi/>' },
} as const;

async function open(page: Page, language: keyof typeof LANGUAGES): Promise<number> {
    const { line, props } = LANGUAGES[language];
    await boot(page);
    const lines = Array.from({ length: LINES }, (_, i) => p(line(i + 1), props));
    await openDocx(page, 'report.docx', storedDocx(documentXml(lines.join(''))));
    await viewAtRest(page);
    return (await viewportScroll(page)).clientHeight;
}

/** The window at rest: how far down it is, and how far the caret stands under
 *  its upper edge. The caret has to be in it. */
async function windowNow(page: Page): Promise<{ top: number; caret: number }> {
    await viewAtRest(page);
    const view = (await page.locator('.editor-viewport').boundingBox())!;
    const caret = (await page.locator('.caret').boundingBox())!;
    expect(caret.y).toBeGreaterThanOrEqual(view.y);
    expect(caret.y + caret.height).toBeLessThanOrEqual(view.y + view.height);
    return { top: (await viewportScroll(page)).scrollTop, caret: caret.y - view.y };
}

/** Presses `key` that often; where the window comes to rest. */
async function press(page: Page, key: string, times = 1): Promise<{ top: number; caret: number }> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
    return windowNow(page);
}

const near = (a: number, b: number, what: string, by = 2): void =>
    expect(Math.abs(a - b), `${what}: ${a}, ${b}`).toBeLessThan(by);

for (const language of ['English', 'Arabic'] as const) {
    test(`${language}: the window goes along, there and back`, async ({ page }) => {
        const step = await open(page, language);
        const seen = [await windowNow(page)];
        let whole = 0;
        for (let n = 1; n <= 6; n++) {
            const now = await press(page, 'PageDown');
            seen.push(now);
            const off = Math.abs(now.top - n * step);
            if (off < 2) {
                whole += 1;
                near(now.caret, seen[0]!.caret, `${n} down, the caret`, BETWEEN_PAGES / 2);
            } else {
                /* Between two pages there is no line at that height. The window
                   gives way as far as it takes to see the nearest. */
                expect(off, `${n} down`).toBeLessThan(BETWEEN_PAGES / 2);
                near(now.caret, MARGIN, `${n} down, the caret`, 3);
            }
        }
        expect(whole).toBeGreaterThan(3);
        for (let n = 5; n >= 0; n--) {
            const now = await press(page, 'PageUp');
            near(now.top, seen[n]!.top, `back at ${n}`);
            near(now.caret, seen[n]!.caret, `back at ${n}, the caret`);
        }
    });
}

test('pressed fast it is as far; the ends of the document stop it; Shift marks', async ({ page }) => {
    const step = await open(page, 'English');
    await burst(page, Array.from({ length: 5 }, () => ({ key: 'PageDown' })));
    const five = await windowNow(page);
    near(five.top, 5 * step, 'five at once', BETWEEN_PAGES / 2);
    const four = await press(page, 'Shift+PageUp');
    near(four.top, 4 * step, 'and one back', BETWEEN_PAGES / 2);
    await expect(page.locator('.selection-rect').first()).toBeVisible();
    /* One by one it is the same window. */
    await page.keyboard.press('Control+Home');
    near((await press(page, 'PageDown', 4)).top, four.top, 'one by one');
    near((await press(page, 'PageDown')).top, five.top, 'one by one');

    /* The last line is in view, and one more key moves nothing. */
    await burst(page, Array.from({ length: 30 }, () => ({ key: 'PageDown' })));
    const end = await windowNow(page);
    await expect(page.locator('.editor-page').last().locator('.caret')).toHaveCount(1);
    const { scrollHeight, clientHeight } = await viewportScroll(page);
    const below = scrollHeight - clientHeight - end.top;
    expect(below, 'the end, or the last line at the upper edge').toBeLessThan(clientHeight);
    expect((await press(page, 'PageDown')).top).toBe(end.top);
    /* One key back is one window back, give or take a line. */
    near((await press(page, 'PageUp')).top, end.top - step, 'back from the end', MARGIN);
    expect((await press(page, 'Control+Home')).top, 'the upper edge of the first page').toBe(0);
});

test('a caret that the wheel left behind is brought back, and what one types is seen', async ({
    page,
}) => {
    await open(page, 'English');
    await page.mouse.move(640, 500);
    await page.mouse.wheel(0, 2600);
    await viewAtRest(page);
    const back = await press(page, 'PageDown');
    await page.keyboard.type('here ');
    expect((await windowNow(page)).top, 'typing in view moves nothing').toBe(back.top);
});
