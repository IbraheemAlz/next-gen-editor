import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { pixels } from './helpers/images';

/* Issues #647 / #648 - a paragraph border set in the real dialog.
 *
 *  - #648: the border takes room. The text moves down by the border's
 *    `w:space` + width, no border pixel touches a glyph, and Enter inside the
 *    paragraph (the new paragraph inherits the borders) grows the ONE box
 *    instead of drawing a second one.
 *  - #647: the border's width follows the zoom. At 200 % it is twice as many
 *    device pixels as at 100 % (it used to be a fixed 1.333 px per point).
 *
 * Evidence is the worker-side pixel read-back of page 0 (`probePagePixels`):
 * headless Chrome never composites the interactive canvas (CLAUDE.md). The
 * border is pure red, so a pixel's missing green is how much ink covers it -
 * summed along a scan line that is the line's thickness, anti-aliased edges
 * included. */

const INPUT = 'textarea[data-nge-hidden-input]';
type Px = [number, number, number, number] | null;

/** How much of the pixel the red border covers, 0..1. */
const redness = (p: Px): number => (p && p[0] - p[1] > 12 && p[0] - p[2] > 12 ? (255 - p[1]) / 255 : 0);
/** Black glyph ink. */
const dark = (p: Px): boolean => !!p && p[0] < 140 && p[1] < 140 && p[2] < 140;

interface Box {
    x: number;
    y: number;
    h: number;
}

/** The caret's rect in page-0-local DEVICE px. */
async function caret(page: Page): Promise<Box> {
    await settle(page);
    return page.evaluate(() => {
        const c = document
            .querySelector('.editor-page[data-page-index="0"] .caret')!
            .getBoundingClientRect();
        const p = document
            .querySelector('.editor-page[data-page-index="0"] canvas')!
            .getBoundingClientRect();
        const dpr = window.devicePixelRatio || 1;
        return { x: (c.left - p.left) * dpr, y: (c.top - p.top) * dpr, h: c.height * dpr };
    });
}

/** Device px per point on page 0 (A4 is 595.3 pt wide). */
async function pxPerPt(page: Page): Promise<number> {
    return page.evaluate(() => {
        const r = document
            .querySelector('.editor-page[data-page-index="0"] canvas')!
            .getBoundingClientRect();
        return (r.width * (window.devicePixelRatio || 1)) / 595.3;
    });
}

/** The thickness (px, fractional) of every red line a scan crosses, in
 *  order. */
async function redLines(page: Page, points: Array<{ x: number; y: number }>): Promise<number[]> {
    const out: number[] = [];
    let run = 0;
    for (const p of await pixels(page, points)) {
        const r = redness(p);
        if (r > 0) run += r;
        else if (run > 0) {
            out.push(run);
            run = 0;
        }
    }
    if (run > 0) out.push(run);
    return out;
}

const scan = (n: number, at: (i: number) => { x: number; y: number }) =>
    Array.from({ length: Math.round(n) }, (_, i) => {
        const p = at(i);
        return { x: Math.round(p.x), y: Math.round(p.y) };
    });

/** What the box around the caret's paragraph looks like: the thickness of
 *  the horizontal lines down a column right of the text, and of the left
 *  line; plus the clear distance (pt) between the glyphs and the lines. */
async function measure(page: Page, rows: number) {
    const s = await pxPerPt(page);
    const c = await caret(page);
    const mid = 300 * s;
    const top = c.y - 14 * s;
    const down = scan(c.h * rows + 40 * s, (i) => ({ x: mid, y: top + i }));
    const left = scan(12 * s, (i) => ({ x: c.x - 12 * s + i, y: c.y + c.h / 2 }));

    /* Every pixel of the band around the text start: the glyphs' first rows
       and columns against the border's last ones. */
    const [w, h] = [Math.round(60 * s), Math.round(c.h + 14 * s)];
    const x0 = Math.round(c.x - 12 * s);
    const grid = scan(w * h, (i) => ({ x: x0 + (i % w), y: Math.round(top) + Math.floor(i / w) }));
    const px = await pixels(page, grid);
    const inkRows: number[] = [];
    const inkCols: number[] = [];
    const redRows: number[] = [];
    const redCols: number[] = [];
    px.forEach((p, i) => {
        const [col, r] = [i % w, Math.floor(i / w)];
        if (dark(p)) {
            inkRows.push(r);
            inkCols.push(col);
        }
        /* The top line, right of the left one; the left line, below the
           top one. */
        if (redness(p) > 0 && col > 12 * s) redRows.push(r);
        if (redness(p) > 0 && r > 14 * s) redCols.push(col);
    });
    return {
        s,
        horizontal: await redLines(page, down),
        left: await redLines(page, left),
        gapAbove: (Math.min(...inkRows) - Math.max(...redRows) - 1) / s,
        gapLeft: (Math.min(...inkCols) - Math.max(...redCols) - 1) / s,
    };
}

/** Pick `value` in the status bar's zoom select and wait for the page card. */
async function zoomTo(page: Page, value: string, scale: number, at100: number): Promise<void> {
    await page.locator('.nge-zoom__select').first().selectOption(value);
    await expect.poll(() => pxPerPt(page)).toBeCloseTo(at100 * scale, 1);
    await settle(page);
}

test('a border from the dialog keeps off the text and doubles its pixels at 200 %', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);

    /* A one-line document, the caret at its start. "H" starts right at its
       advance's side bearing and fills the cap height. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('HHHH');
    await page.keyboard.press('Home');
    const before = await caret(page);

    /* The dialog: 3 pt, red, all four edges. */
    await (await ribbonTool(page, 'Home', 'Paragraph borders')).click();
    const dialog = page.getByRole('dialog', { name: 'Paragraph Borders' });
    await dialog.locator('#nge-para-border-width').fill('24');
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await dialog.getByRole('button', { name: 'Box', exact: true }).click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);

    /* The text moved down by Word's default 1 pt space + the 3 pt line, and
       not sideways. */
    const s = await pxPerPt(page);
    await expect.poll(async () => ((await caret(page)).y - before.y) / s).toBeCloseTo(4, 1);
    expect(Math.abs((await caret(page)).x - before.x)).toBeLessThan(0.5);

    const at100 = await measure(page, 1);
    expect(at100.horizontal, 'one line above, one below').toHaveLength(2);
    expect(at100.left).toHaveLength(1);
    for (const t of [...at100.horizontal, ...at100.left]) {
        expect(Math.abs(t - 3 * at100.s), `${t} px for 3 pt at 100 %`).toBeLessThan(0.35);
    }
    expect(at100.gapAbove, 'clear of the caps').toBeGreaterThan(0.9);
    expect(at100.gapLeft, 'clear of the first letter').toBeGreaterThan(3);

    await zoomTo(page, '2', 2, s);
    const at200 = await measure(page, 1);
    expect(at200.horizontal).toHaveLength(2);
    expect(at200.left).toHaveLength(1);
    for (const [i, t] of [...at200.horizontal, ...at200.left].entries()) {
        const one = [...at100.horizontal, ...at100.left][i]!;
        expect(t / one, `${one} px at 100 %, ${t} px at 200 %`).toBeCloseTo(2, 0);
        expect(Math.abs(t - 3 * at200.s)).toBeLessThan(0.35);
    }
    expect(at200.gapAbove).toBeGreaterThan(0.9);
    expect(at200.gapLeft).toBeGreaterThan(3);
});

test('Enter inside a bordered paragraph grows its box instead of adding one', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('HHHH');
    await (await ribbonTool(page, 'Home', 'Paragraph borders')).click();
    const dialog = page.getByRole('dialog', { name: 'Paragraph Borders' });
    await dialog.locator('#nge-para-border-color').fill('#ff0000');
    await dialog.getByRole('button', { name: 'Box', exact: true }).click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);

    await page.locator(INPUT).focus();
    const first = await caret(page);
    await page.keyboard.press('Enter');
    await page.keyboard.type('second');
    await expect.poll(async () => (await caret(page)).y).toBeGreaterThan(first.y + first.h / 2);
    await page.keyboard.press('Enter');
    await page.keyboard.type('third');
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await expect.poll(async () => (await caret(page)).y).toBeCloseTo(first.y, 0);
    await page.keyboard.press('Home');

    /* Three paragraphs, one box: a column right of the text crosses its top
       and its bottom line only. */
    const three = await measure(page, 3);
    expect(three.horizontal, 'one box around the three paragraphs').toHaveLength(2);
    expect(three.left).toHaveLength(1);
});
