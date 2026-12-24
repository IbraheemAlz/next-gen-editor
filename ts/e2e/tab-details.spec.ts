import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { caretRectAt, client, inCell, openDocx, block, p, tbl } from './helpers/tables';

/* The finer points of tab stops, as Word prints them, through the REAL shell
 * (every input under test is a key press or a click; the caret overlay is
 * read against the page card, in points from the paragraph's left margin):
 *
 * - #884: a line never ends between a tab and the word behind it. A word that
 *   does not fit takes its tab to the next line, however long it is.
 * - #881: a decimal tab aligns `1,234.50` at its decimal point (it stood at
 *   the comma of the thousands).
 * - #882: in a table cell a decimal tab stop aligns a number that has no tab
 *   in front of it.
 * - #880: a bar tab stop is a vertical line on the page (read back from the
 *   worker's canvas, `probePagePixels`), and a tab goes past it. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PAGE = '.editor-page[data-page-index="0"]';
/** A4, the page of a new document, 1-inch margins. */
const PAGE_PT = 595.3;
const MARGIN_PT = 72;
const COLUMN_PT = PAGE_PT - 2 * MARGIN_PT;
/** Liberation Sans' advances at 24 pt, the text of the start page. */
const DIGIT_PT = 0.55615 * 24;
const SIGN_PT = 0.27783 * 24;

test.use({ viewport: { width: 1280, height: 1000 } });

interface Caret {
    /** Points from the left margin. */
    at: number;
    /** Page-local CSS px. */
    y: number;
}

async function caret(page: Page): Promise<Caret> {
    await settle(page);
    await expect(page.locator('.caret')).toHaveCount(1);
    const { x, y, width } = await page.evaluate((card) => {
        const c = document.querySelector('.caret')!.getBoundingClientRect();
        const p = document.querySelector(card)!.getBoundingClientRect();
        return { x: c.left - p.left, y: c.top - p.top, width: p.width };
    }, PAGE);
    return { at: (x * PAGE_PT) / width - MARGIN_PT, y };
}

/** The caret stands `pt` points from the margin (the overlay is placed on
 *  whole device px). */
function expectAt(got: Caret, pt: number, what: string): void {
    expect(Math.abs(got.at - pt), `${what}: ${got.at.toFixed(2)} pt, not ${pt}`).toBeLessThan(0.9);
}

/** Boot, and leave the document one empty left-to-right paragraph. */
async function emptyDocument(page: Page): Promise<void> {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    await (await ribbonTool(page, 'Home', 'Left to right')).click();
    /* In a narrow window the tool stands in a box that stays open, over the
       ruler. */
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await settle(page);
}

/** Click a tab stop onto the ruler `pt` points from the margin, then click
 *  its marker until it is a `kind` one. */
async function clickStop(page: Page, pt: number, kind: string): Promise<void> {
    const strip = (await page.locator('.nge-ruler__strip').boundingBox())!;
    const x = ((MARGIN_PT + pt) * strip.width) / PAGE_PT;
    await page.mouse.click(strip.x + x, strip.y + strip.height / 2);
    await settle(page);
    await clickMarker(page, kind);
}

/** Click the one marker on the ruler until it is a `kind` stop. */
async function clickMarker(page: Page, kind: string): Promise<void> {
    const marker = page.locator('.nge-ruler__tab');
    await expect(marker).toHaveCount(1);
    for (let i = 0; i < 5; i++) {
        if ((await marker.getAttribute('title'))?.startsWith(kind)) return;
        await marker.click();
        await settle(page);
    }
    expect(await marker.getAttribute('title')).toMatch(new RegExp(`^${kind} `));
}

test('#884: a word too long for any line still takes its tab to the next one', async ({ page }) => {
    await emptyDocument(page);
    const first = await caret(page);
    await clickStop(page, 200, 'Right');
    await page.keyboard.type('ab');
    await page.keyboard.press('Tab');
    expectAt(await caret(page), 200, 'behind the tab');
    /* Wider than the whole column: it is cut, but behind its tab on line 2.
       The bug: its first letters filled line 1 behind the tab. */
    const n = Math.ceil(COLUMN_PT / DIGIT_PT) + 3;
    await page.keyboard.type('8'.repeat(n));
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.press('End');
    const line1 = await caret(page);
    expect(line1.y, 'line 1').toBeCloseTo(first.y, 0);
    expectAt(line1, 2 * DIGIT_PT, 'holds `ab` only');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    const line2 = await caret(page);
    expect(line2.y, 'line 2').toBeGreaterThan(first.y + 5);
    expectAt(line2, 0, 'starts with the tab');
    /* A right tab gives way to text wider than the room in front of it: the
       word starts at the margin and fills the line. */
    await page.keyboard.press('End');
    const end = await caret(page);
    expect(end.y, 'still line 2').toBeCloseTo(line2.y, 0);
    expect(end.at, 'filled to the margin').toBeGreaterThan(COLUMN_PT - DIGIT_PT - 1);
});

test('#881: a decimal tab made on the ruler takes `1,234.50` at the decimal point', async ({
    page,
}) => {
    await emptyDocument(page);
    await clickStop(page, 200, 'Decimal');
    await page.keyboard.press('Tab');
    expectAt(await caret(page), 200, 'behind the tab');
    for (const typed of ['1', ',', '2', '3', '4']) {
        await page.keyboard.type(typed);
        /* The integer part grows to the left, the caret stays at the stop. A
           comma nothing follows yet stands behind the number; the next digit
           makes it part of it (the tab used to align the comma instead). */
        expectAt(await caret(page), typed === ',' ? 200 + SIGN_PT : 200, `after ${typed}`);
    }
    await page.keyboard.type('.50');
    expectAt(await caret(page), 200 + SIGN_PT + 2 * DIGIT_PT, 'behind the fraction');
    await page.keyboard.press('Home');
    await page.keyboard.press('ArrowRight');
    expectAt(await caret(page), 200 - 4 * DIGIT_PT - SIGN_PT, 'the first digit');
});

/** Two rows, one column of 100 pt without padding; the cells' paragraphs hold
 *  a decimal tab stop at 60 pt. The text is the start page's. */
const NUMBERS = storedDocx(
    documentXml(
        tbl(
            [2000],
            [1, 2].map(() => [
                [
                    '<w:tcMar><w:left w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tcMar>',
                    `<w:p><w:pPr><w:tabs><w:tab w:val="decimal" w:pos="1200"/></w:tabs></w:pPr></w:p>`,
                ] as [string, string],
            ]),
        ) + p('Below the table.'),
    ),
    stylesXml(
        '<w:docDefaults><w:rPrDefault><w:rPr>' +
            '<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="48"/>' +
            '</w:rPr></w:rPrDefault></w:docDefaults>',
    ),
);

test('#882: a number typed into a cell with a decimal tab stop stands at it without a tab', async ({
    page,
}) => {
    await boot(page);
    await openDocx(page, 'numbers.docx', NUMBERS);
    await expect(page.locator('.a11y-mirror p').last()).toContainText('Below the table.');
    await settle(page);
    /* The cell's left edge: where the paragraph under the table starts, less
       nothing (no indent, no padding). */
    const scale = await page.evaluate(
        (card) => document.querySelector(card)!.getBoundingClientRect().width,
        PAGE,
    );
    const pt = async (x: number): Promise<number> => {
        const { x: cx } = await client(page, x, 0);
        const left = (await page.locator(PAGE).boundingBox())!.x;
        return ((cx - left) * PAGE_PT) / scale;
    };
    const edge = await pt((await caretRectAt(page, block(1))).x);

    /* Click into the first cell and type: the caret waits at the stop while
       the integer part grows to the left of it. */
    const cell = await caretRectAt(page, inCell(block(0), 0, 0));
    await caretRectAt(page, block(1));
    const at = await client(page, cell.x - 20, cell.y + cell.h / 2);
    await page.mouse.click(at.x, at.y);
    const here = async (): Promise<number> => (await caret(page)).at + MARGIN_PT - edge;
    expect(Math.abs((await here()) - 60), `an empty cell: ${await here()}`).toBeLessThan(0.9);
    const size = (await caret(page)).y;
    for (const typed of ['1', '2']) {
        await page.keyboard.type(typed);
        const x = await here();
        expect(Math.abs(x - 60), `after ${typed}: ${x}`).toBeLessThan(0.9);
    }
    await page.keyboard.type('.50');
    const end = await here();
    expect(Math.abs(end - (60 + SIGN_PT + 2 * DIGIT_PT)), `the end: ${end}`).toBeLessThan(0.9);
    await page.keyboard.press('Home');
    const start = await here();
    expect(Math.abs(start - (60 - 2 * DIGIT_PT)), `the first digit: ${start}`).toBeLessThan(0.9);

    /* The next row lines its point up with it: Tab walks to the cell (in a
       cell it is no tab character), a longer number starts further left. */
    await page.keyboard.press('Tab');
    await page.keyboard.type('123');
    const second = await here();
    expect(Math.abs(second - 60), `the next row: ${second}`).toBeLessThan(0.9);
    expect((await caret(page)).y, 'one row down').toBeGreaterThan(size + 5);
    await page.keyboard.type('.5');
    await page.keyboard.press('Home');
    const longer = await here();
    expect(Math.abs(start - longer - DIGIT_PT), `one digit more: ${longer}`).toBeLessThan(0.9);
});

/** How dark the darkest page-0 pixel is around `pt` points from the margin at
 *  the height of `at` (0 = white, 1 = black): the line is thinner than a
 *  device pixel, so it may share two of them. */
async function inkAt(page: Page, pt: number, at: Caret): Promise<number> {
    const card = (await page.locator(PAGE).boundingBox())!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const x = Math.round(((MARGIN_PT + pt) * card.width * dpr) / PAGE_PT);
    const y = Math.round((at.y + 6) * dpr);
    const points = [-1, 0, 1, 2].map((dx) => ({ x: x + dx, y }));
    const px: Array<[number, number, number, number] | null> = await page.evaluate(
        (pts) => (window as any).__engineClient.probePagePixels(0, pts),
        points,
    );
    return Math.max(...px.map((p) => (p && p[3] > 0 ? 1 - Math.max(p[0], p[1], p[2]) / 255 : 0)));
}

test('#880: a bar tab made on the ruler is a line on the page; the Tab key goes past it', async ({
    page,
}) => {
    await emptyDocument(page);
    const first = await caret(page);
    /* One step before it in the ruler's cycle it is a decimal stop: no line. */
    await clickStop(page, 100, 'Decimal');
    expect(await inkAt(page, 100, first), 'a decimal stop').toBeLessThan(0.05);
    await clickMarker(page, 'Bar');
    expect(await inkAt(page, 100, first), 'the line').toBeGreaterThan(0.4);
    expect(await inkAt(page, 92, first), 'left of it').toBeLessThan(0.05);
    expect(await inkAt(page, 108, first), 'right of it').toBeLessThan(0.05);

    /* No stop: the tabs go on over the half-inch grid (36, 72, 108). */
    for (const n of [1, 2, 3]) {
        await page.keyboard.press('Tab');
        expectAt(await caret(page), n * 36, `Tab ${n}`);
    }
    /* Enter keeps the paragraph's stops, so the line runs on without a gap;
       one undo takes the paragraph and its part of the line away. */
    await page.keyboard.press('Enter');
    const second = await caret(page);
    expect(second.y, 'the second paragraph').toBeGreaterThan(first.y + 5);
    const between = { at: 0, y: (first.y + second.y) / 2 };
    expect(await inkAt(page, 100, second), 'beside it').toBeGreaterThan(0.4);
    expect(await inkAt(page, 100, between), 'between the two').toBeGreaterThan(0.4);
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await inkAt(page, 100, second), 'after Undo').toBeLessThan(0.05);

    /* The marker goes on to a left stop: no line, and the tab stops there. */
    await clickMarker(page, 'Left');
    expect(await inkAt(page, 100, first), 'a left stop').toBeLessThan(0.05);
});
