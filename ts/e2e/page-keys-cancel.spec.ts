import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { openDocx, p } from './helpers/tables';

/* Issue #1032 - as many PageUp as PageDown end on the line they began on. Each
 * step lands on the top of a line, so for most heights of the window two down
 * and two up were off by a line or two. Real keys at several heights. */

const LINES = 200;

/** Where the caret is drawn: its page, and its place on it. */
const caret = (page: Page): Promise<{ page: number; x: number; y: number }> =>
    page.evaluate(() => {
        const drawn = document.querySelector('.caret')!;
        const card = drawn.closest<HTMLElement>('.editor-page')!;
        const [a, b] = [drawn.getBoundingClientRect(), card.getBoundingClientRect()];
        return {
            page: Number(card.dataset['pageIndex']),
            x: Math.round(a.left - b.left),
            y: Math.round(a.top - b.top),
        };
    });

const times = (key: string, n: number) => Array.from({ length: n }, () => ({ key }));

test('two pages down and two up meet again, whatever the height of the window', async ({ page }) => {
    await boot(page);
    const body = Array.from({ length: LINES }, (_, i) => p(`line ${i + 1} of the text`)).join('');
    await openDocx(page, 'pages.docx', storedDocx(documentXml(body)));
    const width = page.viewportSize()!.width;
    for (const height of [640, 643, 647, 652, 658, 665, 673, 682, 692]) {
        await page.setViewportSize({ width, height });
        /* The shell tells the engine the new height a frame later. */
        await settle(page);
        await press(page, 'Control+Home');
        await burst(page, [...times('ArrowDown', 60), ...times('ArrowRight', 9)]);
        await settle(page);
        const start = await caret(page);
        await press(page, 'PageDown');
        await press(page, 'PageDown');
        const deep = await caret(page);
        expect(deep.page * 10_000 + deep.y, `${height}: down`).toBeGreaterThan(
            start.page * 10_000 + start.y,
        );
        await press(page, 'PageUp');
        await press(page, 'PageUp');
        expect(await caret(page), `${height}: down and up`).toEqual(start);
        /* The other way round, and all at once. */
        await burst(page, [...times('PageUp', 1), ...times('PageDown', 1)]);
        await settle(page);
        expect(await caret(page), `${height}: up and down`).toEqual(start);
    }
});
