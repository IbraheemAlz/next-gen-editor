import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import {
    boot,
    documentText,
    scrollViewportTo,
    settle,
    sizeDocument,
    viewportScroll,
} from './helpers/editor';
import { openFile } from './helpers/files';

/* Issue #460 — uneven text columns (`<w:cols w:equalWidth="0">` with one
 * `<w:col w:w w:space>` per column) used to lay out as EQUAL columns: the
 * per-column widths were never read. Now every column sits at its own x
 * with its own width, a right-to-left section (`<w:bidi/>`) runs its
 * columns right to left, and a line's click band is its column.
 *
 * Fixture: `crates/format-docx/tests/fixtures/uneven_columns.docx`
 * (`format_docx::test_fixtures::uneven_columns_docx`), A4 with 1-inch
 * margins:
 *   page 1 — LTR, three columns: x 0 / 108 / 306 pt, widths 90 / 180 /
 *            145.3 pt (content-relative), the line between;
 *   page 2 — RTL section of Word's "Right" preset: its FIRST column is the
 *            271.3 pt one on the right (x 180), then 144 pt on the left
 *            (x 0). The paragraphs themselves are left to right.
 *
 * Everything under test is real input: the File menu's file input opens the
 * package, a mouse click lands on a column's first line, Home / End go
 * through the hidden textarea. Evidence is the caret overlay's page-local x
 * (DOM, valid under headless Chrome). For each column: Home after the click
 * puts the caret at the column's left edge (the click landed on THAT
 * column's line, at its start), End puts it within a word of the column's
 * right edge (the line was wrapped to the column's own width). With equal
 * columns every one of these fails: the clicks land on another column's
 * line, or the line ends ~48 pt away. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/uneven_columns.docx', import.meta.url),
);

/** A4 width (11906 twips) and the 1-inch margin, in points. */
const PAGE_W_PT = 595.3;
const MARGIN_PT = 72;
/** A full line ends at most one short word (+ its space) before the
 *  column's right edge; the words of the fixture are under 30 pt. */
const LINE_END_SLACK_PT = 40;

interface Column {
    x: number;
    w: number;
}

const PAGE_1: Column[] = [
    { x: 0, w: 90 },
    { x: 108, w: 180 },
    { x: 306, w: 145.3 },
];
/** Logical order: the first column of the RTL section is the right one. */
const PAGE_2: Column[] = [
    { x: 180, w: 271.3 },
    { x: 0, w: 144 },
];

/** Page `idx`'s card rect and its CSS px per point. */
async function card(page: Page, idx: number): Promise<{ left: number; top: number; k: number }> {
    return page.evaluate(
        ([i, pageW]) => {
            const el = document.querySelector<HTMLElement>(`.editor-page[data-page-index="${i}"]`);
            if (!el) throw new Error(`no page ${i}`);
            const r = el.getBoundingClientRect();
            return { left: r.left, top: r.top, k: r.width / (pageW as number) };
        },
        [idx, PAGE_W_PT] as const,
    );
}

/** The caret overlay's x on page `idx`, in points from the page's left edge. */
async function caretXPt(page: Page, idx: number): Promise<number> {
    await settle(page);
    return page.evaluate(
        ([i, pageW]) => {
            const el = document.querySelector<HTMLElement>(`.editor-page[data-page-index="${i}"]`);
            const caret = el?.querySelector<HTMLElement>('.caret');
            if (!el || !caret) throw new Error(`no caret on page ${i}`);
            return (parseFloat(caret.style.left) * (pageW as number)) / el.getBoundingClientRect().width;
        },
        [idx, PAGE_W_PT] as const,
    );
}

/** Click the first line of `col` on page `idx` just inside its left edge,
 *  then check Home and End against the column's own edges. */
async function checkColumn(page: Page, idx: number, col: Column, what: string): Promise<void> {
    const c = await card(page, idx);
    const left = MARGIN_PT + col.x;
    const right = left + col.w;
    await page.mouse.click(c.left + (left + 0.5) * c.k, c.top + (MARGIN_PT + 5) * c.k);
    await page.keyboard.press('Home');
    await expect
        .poll(async () => Math.abs((await caretXPt(page, idx)) - left), {
            message: `${what}: Home = the column's left edge (${left} pt)`,
        })
        .toBeLessThan(1);
    await page.keyboard.press('End');
    const end = await caretXPt(page, idx);
    expect(end, `${what}: End within a word of the column's right edge`).toBeGreaterThan(
        right - LINE_END_SLACK_PT,
    );
    expect(end, `${what}: End not past the column's right edge`).toBeLessThan(right + 6);
}

test('each uneven column wraps and hit-tests at its own x and width, RTL sections right to left (#460)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await openFile(page, {
        name: 'uneven_columns.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(FIXTURE),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Rightmost');
    /* The file names no font: in Word's Times New Roman its 11 pt text ends
       in column 2. */
    await sizeDocument(page, 12);
    await page.locator('textarea[data-nge-hidden-input]').focus();

    for (const [i, col] of PAGE_1.entries()) {
        await checkColumn(page, 0, col, `page 1, column ${i}`);
    }

    /* Page 2 — bring its top into view (lazy layout grows as it scrolls). */
    const top = await page.evaluate(() => {
        const v = document.querySelector<HTMLElement>('.editor-viewport')!;
        const p = document.querySelector<HTMLElement>('.editor-page[data-page-index="1"]');
        return p ? v.scrollTop + p.getBoundingClientRect().top - v.getBoundingClientRect().top : -1;
    });
    expect(top, 'page 2 is laid out').toBeGreaterThan(0);
    await scrollViewportTo(page, Math.max(0, top - 20));
    expect((await viewportScroll(page)).scrollTop).toBeGreaterThan(0);
    for (const [i, col] of PAGE_2.entries()) {
        await checkColumn(page, 1, col, `page 2 (RTL), column ${i}`);
    }
});
