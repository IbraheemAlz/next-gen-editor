import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle, sizeDocument } from './helpers/editor';
import { openFile } from './helpers/files';

/* Paginator audit fixes (#665, #666, #669), each seen the way a user sees
 * it: where the text lands on the page cards.
 *
 * - #665 — a line taller than the page (a character set to 1000 pt from the
 *   toolbar's font-size box) used to pin the WHOLE rest of its paragraph on
 *   that page, past the bottom margin, never painted: the document kept one
 *   page and the caret at its end was drawn nowhere. Now only the tall line
 *   clips and the lines after it open page 2.
 * - #666 — one paragraph holding a page break between every line (a `.txt`
 *   with form feeds, opened from the File menu) is paginated by a loop. The
 *   heads cut at the breaks used to read as the same content re-placed, so
 *   the watchdog froze the paragraph on its fourth page: 37 pages of text
 *   stacked there and clipped. Every section now gets its page.
 * - #669 — a two-column section closed by a continuous section break is
 *   balanced without running a column past the page: with a heading and two
 *   long paragraphs the old greedy put both paragraphs in column 2, far
 *   below the bottom margin.
 *
 * Everything under test is real input: keys on the hidden textarea, the
 * toolbar's font-size box, the Columns select and the Breaks menu, the File
 * menu's file input. Evidence is DOM only (page cards, the caret and the
 * selection overlays — headless Chrome does not composite the canvas,
 * CLAUDE.md); `__dispatch` only reads the text back. */

test.use({ viewport: { width: 1280, height: 1000 } });

/** A4 (the default page) and its 1-inch margins, in points. */
const PAGE_H_PT = 841.9;
const MARGIN_PT = 72;

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');

/** The indices of the page cards that draw the caret. */
async function caretPages(page: Page): Promise<number[]> {
    await settle(page);
    return page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('.editor-page[data-page-index]')]
            .filter((card) => card.querySelector('.caret'))
            .map((card) => Number(card.dataset.pageIndex)),
    );
}

/** The caret's top on page card `idx`, in points from the page's top edge. */
async function caretTopPt(page: Page, idx: number): Promise<number> {
    return page.evaluate(
        ([i, pageH]) => {
            const card = document.querySelector<HTMLElement>(`.editor-page[data-page-index="${i}"]`)!;
            const caret = card.querySelector<HTMLElement>('.caret')!;
            const k = card.getBoundingClientRect().height / (pageH as number);
            return (caret.getBoundingClientRect().top - card.getBoundingClientRect().top) / k;
        },
        [idx, PAGE_H_PT] as const,
    );
}

const pageCards = (page: Page): Locator => page.locator('.editor-page[data-page-index]');

/** Open `text` as a `.txt` through the File menu's file input. */
async function openText(page: Page, name: string, text: string): Promise<void> {
    await openFile(page, {
        name,
        mimeType: 'text/plain',
        buffer: Buffer.from(text, 'utf8'),
    });
}

test('#665: a page-tall line clips alone and the rest of its paragraph opens page 2', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    /* One paragraph, three lines: "i", then two soft-broken lines. */
    await page.keyboard.type('i');
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('alpha beta gamma');
    await page.keyboard.press('Shift+Enter');
    await page.keyboard.type('delta epsilon');
    await settle(page);
    await expect(pageCards(page)).toHaveCount(1);

    /* Select the "i" and set it to 1000 pt from the toolbar: its line is
       taller than the page's text area (~698 pt). */
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.press('Shift+ArrowRight');
    const size = page.getByLabel('Font size (pt)');
    await size.click();
    await size.fill('1000');
    await size.press('Enter');
    await expect(input(page), 'Enter hands the focus back to the document').toBeFocused();
    await settle(page);

    /* The tall line keeps page 1 alone; the two lines after it open page 2. */
    await expect(pageCards(page)).toHaveCount(2);
    await page.keyboard.press('ControlOrMeta+End');
    await expect
        .poll(() => caretPages(page), { message: 'the last line is drawn on page 2' })
        .toEqual([1]);
    const top = await caretTopPt(page, 1);
    expect(top, 'the second line after the tall one sits near the top of page 2').toBeLessThan(
        MARGIN_PT + 60,
    );
    expect(top).toBeGreaterThanOrEqual(MARGIN_PT - 1);
    expect(await documentText(page)).toContain('delta epsilon');
});

test('#666: one paragraph with a page break after every line gets every page', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await boot(page);
    const sections = 40;
    const text = Array.from({ length: sections }, (_, i) => `Section ${i + 1}`).join('\f');
    await openText(page, 'breaks.txt', text);
    await expect.poll(() => documentText(page), { timeout: 20_000 }).toContain(`Section ${sections}`);

    await expect(pageCards(page)).toHaveCount(sections, { timeout: 20_000 });
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await expect
        .poll(() => caretPages(page), { message: 'the last section is on the last page' })
        .toEqual([sections - 1]);
    const top = await caretTopPt(page, sections - 1);
    expect(top, 'the last section opens its page').toBeLessThan(MARGIN_PT + 30);
    expect(top).toBeGreaterThanOrEqual(MARGIN_PT - 1);
});

/** A paragraph of about 17 column lines (24 pt text runs about 15 of these
 *  characters to a 207 pt column line, 28 pt apart): two
 *  of them overrun one column (25 lines) but the section fits one page. */
function longParagraph(): string {
    const words: string[] = [];
    for (let i = 0; words.join(' ').length < 250; i++) words.push(`alpha${i % 10} lorem ipsum`);
    return words.join(' ');
}

test('#669: a balanced two-column section never runs a column past the page', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await boot(page);
    await openText(
        page,
        'columns.txt',
        [
            /* A heading of three column lines: taller than the empty
               paragraph the break leaves at the section's end, so with two
               EQUAL paragraphs the old greedy (half the section per column)
               moved the first one into column 2 too. */
            'A heading of three lines in a column',
            longParagraph(),
            longParagraph(),
            'After the columns',
        ].join('\n'),
    );
    await expect.poll(() => documentText(page), { timeout: 20_000 }).toContain('After the columns');
    await sizeDocument(page, 24);
    await input(page).focus();

    /* A continuous section break before the last paragraph... */
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('Home');
    await settle(page);
    await (await ribbonTool(page, 'Layout', 'Insert break')).click();
    await page.getByRole('menuitem', { name: 'Section Break (Continuous)' }).click();
    await settle(page);
    /* ...and two columns for the section above it. */
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
    await page.getByRole('button', { name: 'Columns', exact: true }).click();
    await page.getByRole('menuitemradio', { name: 'Two' }).click();
    await settle(page);

    /* Every line of the two-column section is inside page 1's text area:
       the selection overlay draws one rect per line. */
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    const lines = await page.evaluate(
        (pageH) => {
            const out: { card: number; bottomPt: number }[] = [];
            for (const card of document.querySelectorAll<HTMLElement>('.editor-page[data-page-index]')) {
                const box = card.getBoundingClientRect();
                const k = box.height / pageH;
                for (const r of card.querySelectorAll<HTMLElement>('.selection-rect')) {
                    out.push({
                        card: Number(card.dataset.pageIndex),
                        bottomPt: (r.getBoundingClientRect().bottom - box.top) / k,
                    });
                }
            }
            return out;
        },
        PAGE_H_PT,
    );
    const onFirst = lines.filter((l) => l.card === 0);
    expect(onFirst.length, 'the section is laid out on page 1').toBeGreaterThan(20);
    const deepest = Math.max(...onFirst.map((l) => l.bottomPt));
    expect(deepest, 'no column runs past the bottom margin').toBeLessThanOrEqual(
        PAGE_H_PT - MARGIN_PT + 0.5,
    );
    /* At most the paragraph after the section moves to page 2. */
    expect(lines.filter((l) => l.card > 0).length).toBeLessThanOrEqual(1);
});
