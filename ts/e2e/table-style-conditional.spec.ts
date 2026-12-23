import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';

/* Issue #356 — conditional table-style formatting. A table naming a
 * "Grid Table 4"-shaped style (`<w:tblStyle>`) with `<w:tblLook>` first
 * row + first column on takes the style's `firstRow` part (white bold
 * text on a shaded header row), its `band1Horz` part (shaded odd body
 * rows) and its `firstCol` part (a bold first column) — with NO direct
 * formatting in the table. Before #356 the reader preserved the style and
 * the look but nothing resolved them: the header row read as plain text.
 *
 * Fixture: `crates/format-docx/tests/fixtures/banded_table_style.docx`
 * (`format_docx::test_fixtures::banded_table_style_docx`): an intro
 * paragraph, a 5 x 3 table (Region / Q1 / Q2 header, four body rows), a
 * closing paragraph.
 *
 * Everything under test goes through the REAL UI: the File menu's file
 * input opens the package, a mouse click on the page canvas places the
 * caret in a cell (`pointer.ts` -> `PLACE_CARET_AT_POINT`), the hidden
 * textarea takes the typing, and the toolbar's Bold button reports the
 * caret's effective formatting; the accessibility mirror's cell spans
 * report the runs' (DOM-only evidence, valid under headless Chrome). The
 * click target is read off the engine (a caret rect inside the cell) and
 * the caret parked elsewhere before the click — `__dispatch` is setup
 * only. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/banded_table_style.docx', import.meta.url),
);

declare global {
    interface Window {
        __dispatch: (cmd: unknown) => Promise<any>;
    }
}

/** Engine path of the first paragraph of table cell `(row, col)` (the
 *  table is body block 1). */
function cellPath(row: number, col: number): unknown[] {
    return [
        { kind: 'BLOCK', idx: 1 },
        { kind: 'CELL', row, col },
        { kind: 'BLOCK', idx: 0 },
    ];
}

/** `font-weight` of every mirrored span of cell `(row, col)`. */
async function mirrorWeights(page: Page, row: number, col: number): Promise<string[]> {
    return page
        .locator(`.a11y-mirror td[role="gridcell"][data-row="${row}"][data-col="${col}"] span`)
        .evaluateAll((spans) => spans.map((s) => getComputedStyle(s).fontWeight));
}

/** The toolbar Bold button's state. */
function boldButton(page: Page): Promise<string | null> {
    return page.locator('.nge-tfmt__btn--bold').getAttribute('aria-pressed');
}

/** Where the caret waits before a click, and the Bold state it reads
 *  there: the intro paragraph (regular) or the header cell "Region"
 *  (bold) — always the OPPOSITE of what the click must report, so only
 *  the click can make the toolbar agree. */
const PARK_REGULAR = { steps: [{ kind: 'BLOCK', idx: 0 }], bold: 'false' };
const PARK_BOLD = { steps: cellPath(0, 0), bold: 'true' };

/** Click (a real mouse click on the page canvas) one character into cell
 *  `(row, col)`. The point is the engine's caret rect there; the caret is
 *  parked at `park` first. */
async function clickCell(
    page: Page,
    row: number,
    col: number,
    park: { steps: unknown[]; bold: string },
): Promise<void> {
    const caret = await page.evaluate(
        async ({ steps, parkSteps }) => {
            const at = { path: { steps }, offset: 1 };
            const sel = await window.__dispatch({
                type: 'SET_SELECTION',
                range: { start: at, end: at },
                caret: at,
            });
            if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
            const parked = { path: { steps: parkSteps }, offset: 0 };
            await window.__dispatch({
                type: 'SET_SELECTION',
                range: { start: parked, end: parked },
                caret: parked,
            });
            return sel.caret as { x: number; y: number; w: number; h: number };
        },
        { steps: cellPath(row, col), parkSteps: park.steps },
    );
    expect(caret.h).toBeGreaterThan(0);
    await settle(page);
    await expect.poll(() => boldButton(page)).toBe(park.bold);
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    await page.mouse.click(box.x + caret.x / dpr, box.y + (caret.y + caret.h / 2) / dpr);
}

test.use({ viewport: { width: 1280, height: 1400 } });

test('a banded table style formats the header row, the bands and the first column', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);

    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'banded_table_style.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(FIXTURE),
    });
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toContain('Source: the regional offices.');
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(15);

    /* The accessibility mirror reports the runs' EFFECTIVE weight: the
       header row and the first column bold (the style's firstRow /
       firstCol parts), the other body cells regular. */
    for (const col of [0, 1, 2]) {
        await expect.poll(() => mirrorWeights(page, 0, col)).toEqual(['700']);
    }
    await expect.poll(() => mirrorWeights(page, 2, 0)).toEqual(['700']);
    await expect.poll(() => mirrorWeights(page, 2, 1)).toEqual(['400']);
    await expect.poll(() => mirrorWeights(page, 3, 2)).toEqual(['400']);

    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();

    /* A click in the header cell "Q1": the toolbar reads it bold. */
    await clickCell(page, 0, 1, PARK_REGULAR);
    await expect.poll(() => boldButton(page), { timeout: 5_000 }).toBe('true');
    /* A body cell of the second column: regular. */
    await clickCell(page, 2, 1, PARK_BOLD);
    await expect.poll(() => boldButton(page), { timeout: 5_000 }).toBe('false');
    /* The first column of a body row: bold. */
    await clickCell(page, 4, 0, PARK_REGULAR);
    await expect.poll(() => boldButton(page), { timeout: 5_000 }).toBe('true');

    /* Typing at the end of the header cell: the new text is header text —
       bold in the mirror and on the toolbar, with no direct formatting. */
    await clickCell(page, 0, 1, PARK_REGULAR);
    await page.keyboard.press('End');
    await page.keyboard.type(' total');
    await expect(
        page.locator('.a11y-mirror td[role="gridcell"][data-row="0"][data-col="1"]'),
    ).toHaveText('Q1 total');
    await expect.poll(() => mirrorWeights(page, 0, 1)).toEqual(['700']);
    await expect.poll(() => boldButton(page), { timeout: 5_000 }).toBe('true');
});

const TABLE_GRID = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/table_grid.docx', import.meta.url),
);

/** Page-local device-px caret rect at `offset` of the paragraph at
 *  `steps` (setup read-back: the selection is moved, nothing else). */
async function caretRect(
    page: Page,
    steps: unknown[],
    offset = 0,
): Promise<{ x: number; y: number; w: number; h: number }> {
    return page.evaluate(
        async ({ steps, offset }) => {
            const at = { path: { steps }, offset };
            const sel = await window.__dispatch({
                type: 'SET_SELECTION',
                range: { start: at, end: at },
                caret: at,
            });
            if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
            return sel.caret as { x: number; y: number; w: number; h: number };
        },
        { steps, offset },
    );
}

/** Does any of `points` (page 0, device px) hold dark ink on the painted
 *  canvas (worker-side read-back — headless Chrome never composites the
 *  interactive canvas, CLAUDE.md)? */
async function anyInk(page: Page, points: Array<{ x: number; y: number }>): Promise<boolean> {
    const px: Array<number[] | null> = await page.evaluate(
        (pts) => (window as any).__engineClient.probePagePixels(0, pts),
        points,
    );
    return px.some((p) => !!p && p[3] === 255 && p[0]! < 128 && p[1]! < 128 && p[2]! < 128);
}

/** `n + 1` points from `(x0, y0)` to `(x1, y1)`. */
function scan(x0: number, y0: number, x1: number, y1: number, n = 24): Array<{ x: number; y: number }> {
    return Array.from({ length: n + 1 }, (_, i) => ({
        x: x0 + ((x1 - x0) * i) / n,
        y: y0 + ((y1 - y0) * i) / n,
    }));
}

/* The default table of every Word document: "Table Grid" as Word for the
 * web writes it (fixture `table_grid.docx`, built in code from that
 * markup — `format_docx::test_fixtures::table_grid_docx`). The style
 * formats through its BASE properties only: its `<w:tblBorders>` draw the
 * whole grid (perimeter AND inside edges), its `<w:pPr>` single-spaces
 * the cell paragraphs. Before #356 the table drew no line at all. The
 * evidence is the painted page (worker-side pixel read-back) between the
 * cells' carets, and the row pitch. */
test('a Table Grid table draws its whole grid and single-spaces its cells', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);

    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'table_grid.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(TABLE_GRID),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('After the table.');
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(6);

    const at = (row: number, col: number): unknown[] => cellPath(row, col);
    const a1 = await caretRect(page, at(0, 0));
    const b1 = await caretRect(page, at(0, 1));
    const a2 = await caretRect(page, at(1, 0));
    /* Device px per pt: the intro's caret sits on the 1 in margin. */
    const scale = (await caretRect(page, [{ kind: 'BLOCK', idx: 0 }])).x / 72;
    const midCol = (a1.x + b1.x) / 2;
    const midLine = a1.y + a1.h / 2;

    /* insideH between rows 1 and 2, in the blank middle of column 1. */
    await expect
        .poll(() => anyInk(page, scan(midCol, a1.y + a1.h, midCol, a2.y)), { timeout: 10_000 })
        .toBe(true);
    /* insideV between the columns: in the 108-twip cell margin left of B1. */
    expect(await anyInk(page, scan(b1.x - 10 * scale, midLine, b1.x - 1, midLine))).toBe(true);
    /* The perimeter: above the first row, left of the first column. */
    expect(await anyInk(page, scan(midCol, a1.y - 8 * scale, midCol, a1.y - 1))).toBe(true);
    expect(await anyInk(page, scan(a1.x - 10 * scale, midLine, a1.x - 1, midLine))).toBe(true);

    /* Single-spaced cells: the row pitch is one single line (the text's
       height plus the face's line gap), not the docDefaults' 1.08. */
    expect((a2.y - a1.y) / a1.h).toBeLessThan(1.07);
});

/* Issue #725 — a row inserted into a table formatted by a table style
 * takes the style like the rows around it. The new cells used to get
 * Word's default grid as DIRECT borders (black), which beat the style's
 * light-blue edges on the page and were written into the file. The
 * insert goes through the real context menu (a right-click on the page
 * canvas); the evidence is the painted page (worker-side pixel read-back
 * of the new row's column line) and the saved `word/document.xml` (a
 * read-only `SAVE_DOCX`). */
test('a row inserted into a styled table takes the style, not direct black borders', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);

    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'banded_table_style.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: readFileSync(FIXTURE),
    });
    await expect
        .poll(() => documentText(page), { timeout: 15_000 })
        .toContain('Source: the regional offices.');
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(15);
    await page.locator('textarea[data-nge-hidden-input]').focus();

    /* Right-click in the body cell "30" (row 2, column 1) -> Insert row below. */
    const target = await caretRect(page, cellPath(2, 1), 1);
    const home = [{ kind: 'BLOCK', idx: 0 }];
    await caretRect(page, home);
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const pt = { x: box.x + target.x / dpr, y: box.y + (target.y + target.h / 2) / dpr };
    /* The menu acts on the cell the caret is in: click into it first. */
    await page.mouse.click(pt.x, pt.y);
    await settle(page);
    await page.mouse.click(pt.x, pt.y, { button: 'right' });
    await page.getByRole('menuitem', { name: 'Insert row below' }).click();
    await settle(page);
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(18);

    /* The new row (row 3): its column line between cells 0 and 1 is the
       style's light blue (8EAADB), never black. */
    const a = await caretRect(page, cellPath(3, 0));
    const b = await caretRect(page, cellPath(3, 1));
    const scale = (await caretRect(page, home)).x / 72;
    const mid = a.y + a.h / 2;
    const line = scan(b.x - 10 * scale, mid, b.x - 1, mid);
    const px: Array<number[] | null> = await page.evaluate(
        (pts) => (window as any).__engineClient.probePagePixels(0, pts),
        line,
    );
    /* Darker than the band fill (D9E2F3) the new row also takes: the line. */
    const inked = px.filter((p): p is number[] => !!p && p[3] === 255 && p[0]! < 200);
    expect(inked.length, 'the new row has a column line').toBeGreaterThan(0);
    for (const p of inked) {
        expect(p[2]! - p[0]!, `bluish, not black: ${p.join(',')}`).toBeGreaterThan(30);
    }

    /* The file: no direct cell borders or shading were minted. */
    const saved = await page.evaluate(async () => {
        const evt = await window.__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(saved, 'SAVE_DOCX succeeds').not.toBeNull();
    const xml = readZipEntry(new Uint8Array(saved as number[]), 'word/document.xml');
    expect(xml.split('<w:tr>').length - 1).toBe(6);
    expect(xml).not.toContain('<w:tcBorders>');
});
