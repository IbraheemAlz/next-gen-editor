import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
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
 *   in front of it. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PAGE = '.editor-page[data-page-index="0"]';
/** A4, the page of a new document, 1-inch margins. */
const PAGE_PT = 595.3;
const MARGIN_PT = 72;
const COLUMN_PT = PAGE_PT - 2 * MARGIN_PT;
/** Liberation Sans' advances at 12 pt, the size of a new document's text. */
const DIGIT_PT = 0.55615 * 12;
const SIGN_PT = 0.27783 * 12;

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
    await page.getByRole('button', { name: 'Left to right' }).click();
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
    const marker = page.locator('.nge-ruler__tab');
    await expect(marker).toHaveCount(1);
    for (let i = 0; i < 5; i++) {
        if ((await marker.getAttribute('title'))?.startsWith(kind)) return;
        await marker.click();
        await settle(page);
    }
    throw new Error(`no ${kind} stop: ${await marker.getAttribute('title')}`);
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
    expect(line1.at, 'holds the text in front of the tab only').toBeLessThan(20);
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
        /* The integer part grows to the left: the caret stays at the stop
           (it moved on behind the comma). */
        expectAt(await caret(page), 200, `after ${typed}`);
    }
    await page.keyboard.type('.50');
    expectAt(await caret(page), 200 + SIGN_PT + 2 * DIGIT_PT, 'behind the fraction');
    await page.keyboard.press('Home');
    await page.keyboard.press('ArrowRight');
    expectAt(await caret(page), 200 - 4 * DIGIT_PT - SIGN_PT, 'the first digit');
});

/** Two rows, one column of 100 pt without padding; the cells' paragraphs hold
 *  a decimal tab stop at 60 pt. */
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
    expect(end, `behind the fraction: ${end}`).toBeGreaterThan(60 + 10);
    await page.keyboard.press('Home');
    const start = await here();
    expect(start, `the first digit: ${start}`).toBeLessThan(60 - 8);
    expect(start).toBeGreaterThan(60 - 20);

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
    expect(longer, `one digit more: ${longer} against ${start}`).toBeLessThan(start - 4);
});
