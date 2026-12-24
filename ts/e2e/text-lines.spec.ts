import { test, expect, type Page } from '@playwright/test';
import { boot, settle, sizeDocument } from './helpers/editor';
import { pixels } from './helpers/images';

/* Issue #1213 - the line under a text covers whole pixels: under every line of
 * the page it is as thin and as black as under the next one, at every zoom. It
 * used to lie between two rows of pixels under four lines in five, thick and
 * grey.
 *
 * Evidence is the worker-side pixel read-back of page 0 (`probePagePixels`):
 * headless Chrome never composites the interactive canvas (CLAUDE.md). */

const INPUT = 'textarea[data-nge-hidden-input]';
const LINES = 10;
/** The size of the text, in points. */
const SIZE = 12;

/** The caret, in device pixels of page 0. */
async function caret(page: Page): Promise<{ x: number; y: number; h: number }> {
    await settle(page);
    return page.evaluate(() => {
        const card = document.querySelector('.editor-page[data-page-index="0"]')!;
        const c = card.querySelector('.caret')!.getBoundingClientRect();
        const p = card.querySelector('canvas')!.getBoundingClientRect();
        const dpr = window.devicePixelRatio || 1;
        return { x: (c.left - p.left) * dpr, y: (c.top - p.top) * dpr, h: c.height * dpr };
    });
}

/** Device pixels per point: A4 is 595.3 pt wide. */
const pxPerPt = (page: Page): Promise<number> =>
    page.evaluate(() => {
        const c = document.querySelector('.editor-page[data-page-index="0"] canvas')!;
        return (c.getBoundingClientRect().width * (window.devicePixelRatio || 1)) / 595.3;
    });

test('the line under a text is thin and black under every line, at every zoom', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await boot(page);
    await sizeDocument(page, SIZE);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('ControlOrMeta+u');
    for (let i = 0; i < LINES; i++) {
        if (i > 0) await page.keyboard.press('Enter');
        /* A column through the blanks crosses the line and no letter. */
        await page.keyboard.type('n            n', { delay: 5 });
    }
    const at100 = await pxPerPt(page);

    for (const zoom of ['1', '1.25', '1.5', '2']) {
        await page.locator('.nge-zoom__select').first().selectOption(zoom);
        await expect.poll(() => pxPerPt(page)).toBeCloseTo(at100 * Number(zoom), 1);
        const s = await pxPerPt(page);
        await page.keyboard.press('ControlOrMeta+End');
        const last = await caret(page);
        await page.keyboard.press('ControlOrMeta+Home');
        const { x, y } = await caret(page);
        const column = Array.from({ length: Math.round(last.y + last.h * 1.2 - y) }, (_, i) => ({
            x: Math.round(x + 25 * s),
            y: Math.round(y) + i,
        }));
        const lines: number[] = [];
        let above = false;
        for (const px of await pixels(page, column)) {
            /* Where nothing is painted the white of the page's element shows. */
            const level = px![3] === 0 ? 255 : px![0];
            expect([0, 255], `${zoom}: a grey pixel (${level})`).toContain(level);
            if (level === 0 && above) lines[lines.length - 1]! += 1;
            else if (level === 0) lines.push(1);
            above = level === 0;
        }
        const thick = Math.max(1, Math.round(SIZE * 0.06 * s));
        expect(lines, `the lines at ${zoom}`).toEqual(Array(LINES).fill(thick));
    }
});
