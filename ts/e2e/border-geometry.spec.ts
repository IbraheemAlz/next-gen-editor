import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { client, openDocx, p, tbl } from './helpers/tables';

/* Borders, boxes and shading measure like Word's own page rendering.
 *
 *  - #875: a table row starts with the room of its top line, the last row
 *    ends with its bottom line. A row used to be as high as its text, so a
 *    thick line was painted over the glyphs and a long table broke too late.
 *  - #823: a paragraph box that goes on on the next page stays OPEN there:
 *    no line at the bottom of the page, none at the top of the next one.
 *  - #822: a shaded paragraph is filled from indent to indent, 1.5 pt outside
 *    the text, and the spacing down to the next one of the same indents too.
 *    Its letters stand on the colour, not in white boxes.
 *
 * The documents come in through the File menu; every edit is a real key, the
 * toolbar or a real click. Evidence is the caret the user sees and the
 * worker-side pixel read-back (headless Chrome never composites the
 * interactive canvas, CLAUDE.md). Lines are pure red: a pixel's missing green
 * is how much of it the line covers. */

test.use({ viewport: { width: 1280, height: 1400 } });

const INPUT = 'textarea[data-nge-hidden-input]';
type Px = [number, number, number, number] | null;
interface Box {
    x: number;
    y: number;
    h: number;
}

const redness = (c: Px): number =>
    c && c[0] - c[1] > 12 && c[0] - c[2] > 12 ? (255 - c[1]) / 255 : 0;
const yellow = (c: Px): boolean => !!c && c[0] > 240 && c[1] > 240 && c[2] < 40;
const white = (c: Px): boolean => !!c && c[0] > 240 && c[1] > 240 && c[2] > 240;

const pix = (page: Page, idx: number, points: Array<{ x: number; y: number }>): Promise<Px[]> =>
    page.evaluate(
        ({ idx, pts }) => (window as any).__engineClient.probePagePixels(idx, pts),
        { idx, pts: points.map((q) => ({ x: Math.round(q.x), y: Math.round(q.y) })) },
    );

/** Device px per point: page `idx` is `widthPt` wide. */
const scaleOf = (page: Page, widthPt: number): Promise<number> =>
    page.evaluate((w) => {
        const r = document
            .querySelector('.editor-page[data-page-index="0"] canvas')!
            .getBoundingClientRect();
        return (r.width * (window.devicePixelRatio || 1)) / w;
    }, widthPt);

/** The caret on page `idx` in page-local device px; `null` when it is on
 *  another page. */
async function caretOn(page: Page, idx: number): Promise<Box | null> {
    await settle(page);
    return page.evaluate((i) => {
        const root = document.querySelector(`.editor-page[data-page-index="${i}"]`);
        const c = root?.querySelector('.caret')?.getBoundingClientRect();
        const q = root?.querySelector('canvas')?.getBoundingClientRect();
        if (!c || !q || c.height === 0) return null;
        const dpr = window.devicePixelRatio || 1;
        return { x: (c.left - q.left) * dpr, y: (c.top - q.top) * dpr, h: c.height * dpr };
    }, idx);
}

async function caret(page: Page): Promise<Box> {
    const c = await caretOn(page, 0);
    expect(c, 'the caret is on page 1').not.toBeNull();
    return c!;
}

/** The thickness (px) of every red line crossed going from `a` to `b`. */
async function redLines(
    page: Page,
    idx: number,
    a: { x: number; y: number },
    b: { x: number; y: number },
): Promise<number[]> {
    const n = Math.max(1, Math.round(Math.max(Math.abs(b.x - a.x), Math.abs(b.y - a.y))));
    const pts = Array.from({ length: n + 1 }, (_, i) => ({
        x: a.x + ((b.x - a.x) * i) / n,
        y: a.y + ((b.y - a.y) * i) / n,
    }));
    const out: number[] = [];
    let run = 0;
    for (const c of await pix(page, idx, pts)) {
        const r = redness(c);
        if (r > 0) run += r;
        else if (run > 0) {
            out.push(run);
            run = 0;
        }
    }
    if (run > 0) out.push(run);
    return out;
}

/** Letter with one-inch margins: a 468 pt text area. */
const LETTER =
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

const line = (edge: string, eighths: number, space = 0): string =>
    `<w:${edge} w:val="single" w:sz="${eighths}" w:space="${space}" w:color="FF0000"/>`;

/** Open `body` (10 pt text) through the File menu. */
async function open(page: Page, name: string, body: string, waitFor: string): Promise<void> {
    await boot(page);
    const styles = stylesXml(
        '<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="20"/></w:rPr></w:rPrDefault></w:docDefaults>',
    );
    await openDocx(page, name, storedDocx(documentXml(body), styles));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain(waitFor);
}

test('every table row makes room for the line above it (#875)', async ({ page }) => {
    test.setTimeout(60_000);
    const edges = ['top', 'left', 'bottom', 'right', 'insideH', 'insideV'];
    const table = tbl(
        [3000, 3000],
        [
            [p('HHHH'), p('H')],
            [p('HHHH'), p('H')],
        ],
    ).replace(
        '<w:tblGrid>',
        `<w:tblPr><w:tblW w:w="6000" w:type="dxa"/><w:tblBorders>${edges
            .map((e) => line(e, 24))
            .join('')}</w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr><w:tblGrid>`,
    );
    const body = p('HHHH') + p('HHHH') + table + p('after') + LETTER;
    await open(page, 'thick-lines.docx', body, 'after');
    const s = await scaleOf(page, 612);

    /* Down through the document, one line per key. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    const at = [await caret(page)];
    for (let i = 0; i < 4; i++) {
        await page.keyboard.press('ArrowDown');
        at.push(await caret(page));
    }
    const pitch = at[1]!.y - at[0]!.y;
    const more = (i: number): number => (at[i]!.y - at[i - 1]!.y - pitch) / s;
    expect(more(2), 'the table starts with its 3 pt top line').toBeCloseTo(3, 1);
    expect(more(3), 'the second row starts with the line between them').toBeCloseTo(3, 1);
    expect(more(4), 'the bottom line takes room too').toBeCloseTo(3, 1);

    /* Tab in the last cell adds a row of the same pitch. */
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.type('HHHH');
    const added = await caret(page);
    expect((added.y - at[3]!.y - pitch) / s).toBeCloseTo(3, 1);

    /* Four lines of 3 pt down the first column, right of its text. */
    const x = at[2]!.x + 70 * s;
    const lines = await redLines(
        page,
        0,
        { x, y: at[1]!.y },
        { x, y: added.y + added.h + 20 * s },
    );
    expect(lines).toHaveLength(4);
    for (const t of lines) expect(Math.abs(t - 3 * s), `${t} px for 3 pt`).toBeLessThan(0.35);

    /* A real click on the painted line's far side lands in the row below
       it, not in the row whose text is nearer. */
    const pt = await client(page, at[3]!.x + 2 * s, at[3]!.y + 2 * s);
    await page.mouse.click(pt.x, pt.y);
    expect((await caret(page)).y).toBeCloseTo(at[3]!.y, 0);
});

test('the toolbar’s table: a row is its text and its half-point line (#875)', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    await page.getByRole('button', { name: 'Insert 3×3 table' }).click();
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.type('one');
    const one = await caret(page);
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    const two = await caret(page);
    for (let i = 0; i < 3; i++) await page.keyboard.press('Tab');
    await page.keyboard.type('next row');
    const next = await caret(page);
    const s = await scaleOf(page, 595.3);
    expect((next.y - two.y - (two.y - one.y)) / s).toBeCloseTo(0.5, 1);
});

test('a paragraph box stays open at a page break (#823)', async ({ page }) => {
    test.setTimeout(60_000);
    const box = `<w:pBdr>${['top', 'left', 'bottom', 'right']
        .map((e) => line(e, 16, 4))
        .join('')}</w:pBdr>`;
    const sect =
        '<w:sectPr><w:pgSz w:w="8000" w:h="4000"/>' +
        '<w:pgMar w:top="600" w:right="800" w:bottom="600" w:left="800" w:header="200" w:footer="200" w:gutter="0"/></w:sectPr>';
    await open(page, 'boxed.docx', p('HHHH', box) + sect, 'HHHH');
    const s = await scaleOf(page, 400);

    /* The box grows with every Enter until it needs a second page. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+End');
    for (let i = 0; i < 13; i++) {
        await page.keyboard.press('Enter');
        await page.keyboard.type('HHHH');
    }
    await settle(page);
    await expect.poll(() => caretOn(page, 1), { timeout: 15_000 }).not.toBeNull();
    const end = (await caretOn(page, 1))!;
    await page.keyboard.press('ControlOrMeta+Home');
    let last = (await caretOn(page, 0))!;
    const first0 = last;
    let first: Box | null = null;
    for (let i = 0; i < 13 && !first; i++) {
        await page.keyboard.press('ArrowDown');
        const c = await caretOn(page, 0);
        if (c) last = c;
        else first = await caretOn(page, 1);
    }
    expect(first, 'the caret walked onto page 2').not.toBeNull();

    const right = 150 * s;
    const bottom = 200 * s - 2;
    const across = (y: number) => [{ x: first0.x - 12 * s, y }, { x: first0.x - s, y }] as const;
    /* Page 1: one line at the top, none below the last line; the left line
       is there beside the last line. */
    const down = { x: first0.x + right, y: first0.y - 14 * s };
    expect(await redLines(page, 0, down, { x: down.x, y: bottom })).toHaveLength(1);
    const [a, b] = across(last.y + last.h - s);
    expect(await redLines(page, 0, a, b), 'the side line runs to the page cut').toHaveLength(1);
    /* Page 2: no line above the first line, one below the last. */
    const [c, d] = across(first!.y + s);
    expect(await redLines(page, 1, c, d), 'and goes on at the top').toHaveLength(1);
    const x = end.x + right / 2;
    expect(await redLines(page, 1, { x, y: 2 }, { x, y: end.y + end.h - s })).toHaveLength(0);
    expect(await redLines(page, 1, { x, y: 2 }, { x, y: bottom })).toHaveLength(1);
});

test('shading runs from indent to indent and over the gap (#822)', async ({ page }) => {
    test.setTimeout(60_000);
    const shaded =
        '<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>' +
        '<w:spacing w:before="0" w:after="400"/><w:ind w:left="720" w:right="720"/>';
    await open(page, 'shaded.docx', p('before') + p('HHHH', shaded) + LETTER, 'HHHH');
    const s = await scaleOf(page, 612);

    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('Home');
    const one = await caret(page);
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('second');
    await page.keyboard.press('Home');
    const two = await caret(page);
    expect((two.y - one.y) / s, 'the 20 pt after the first').toBeGreaterThan(30);

    const mid = one.y + one.h / 2;
    const gap = (one.y + one.h + two.y) / 2;
    const [margin, edge, text, between, right, outside, below] = await pix(page, 0, [
        { x: one.x - 20 * s, y: mid },
        { x: one.x - 0.8 * s, y: mid },
        { x: one.x + 60 * s, y: mid },
        { x: one.x + 60 * s, y: gap },
        /* The text area: 612 - 2 x 72 pt, less the two indents. */
        { x: one.x + (396 + 0.8) * s, y: gap },
        { x: one.x + (396 + 5) * s, y: mid },
        { x: one.x + 60 * s, y: two.y + two.h + 10 * s },
    ]);
    /* The text stands ON the colour: no pixel of the line is blank, the
       letters' boxes included (they used to be white). */
    const across = await pix(
        page,
        0,
        Array.from({ length: Math.round(40 * s) }, (_, i) => ({ x: one.x + i, y: mid })),
    );
    expect(across.filter((c) => !c || c[3] !== 255 || white(c))).toHaveLength(0);

    expect(white(margin!), 'the indent stays white').toBe(true);
    expect(yellow(edge!), 'filled 1.5 pt outside the text').toBe(true);
    expect(yellow(text!)).toBe(true);
    expect(yellow(between!), 'the spacing between the two').toBe(true);
    expect(yellow(right!)).toBe(true);
    expect(white(outside!), 'the right indent stays white').toBe(true);
    expect(white(below!), 'the spacing after the last one').toBe(true);
});
