import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { dispatch, insertPng, originalSize, RED, waitForImages } from './helpers/images';

/* Issue #720 — a picture inserted through the toolbar's REAL file input
 * lands the way Word puts it: at its NATURAL size (pixels at 96 dpi, or the
 * density the file declares), shrunk — never enlarged — to the text column
 * at the caret (the section's column, or the content width of the table cell
 * the caret is in). It used to be scaled to a fixed 6 in whatever its pixel
 * size (a 120 x 80 px icon came out 5 486 400 x 3 657 600 EMU).
 *
 * The behaviour under test is the whole real path: `File` on the
 * `input[type=file]` -> `change` -> `InsertImageButton` (reads the bytes,
 * probes the pixel size with `createImageBitmap`) -> `INSERT_IMAGE` ->
 * engine. Evidence is engine truth: `GET_IMAGE_RECTS` `width_emu` /
 * `height_emu`. `__dispatch` only seeds the table and parks the caret in a
 * cell, and reads the section geometry the expectation is derived from. */

test.use({ viewport: { width: 1280, height: 1400 } });

/** EMU per CSS px at 96 dpi. */
const PX = 9525;
/** EMU per point. */
const PT = 12700;

/** The text column at the caret, EMU: the section's content width split by
 *  its columns, from the geometry the engine reports on the wire. */
async function columnEmu(page: Page): Promise<number> {
    const evt = await dispatch(page, { type: 'MOVE_CARET', direction: 'DocHome', extend: false });
    const g = evt.section_geometry;
    if (!g) throw new Error(`no section_geometry on ${evt.type}`);
    const n = Math.max(1, g.columns as number);
    const columnPt =
        (g.width_pt - g.margin_left_pt - g.margin_right_pt - (n - 1) * g.column_gutter_pt) / n;
    return Math.round(columnPt * PT);
}

/** A 1 x 8 table in front of the empty paragraph, the caret in its cell
 *  `col` (a narrow cell: well under an inch of content). */
async function caretInNarrowCell(page: Page, col: number): Promise<void> {
    await page.evaluate(async (c) => {
        const d = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        const t = await d({
            type: 'INSERT_TABLE',
            at: { steps: [{ kind: 'BLOCK', idx: 0 }] },
            rows: 1,
            cols: 8,
        });
        if (t.type === 'ERROR') throw new Error(`INSERT_TABLE: ${t.message}`);
        const at = {
            path: {
                steps: [
                    { kind: 'BLOCK', idx: 0 },
                    { kind: 'CELL', row: 0, col: c },
                    { kind: 'BLOCK', idx: 0 },
                ],
            },
            offset: 0,
        };
        const s = await d({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
        if (s.type === 'ERROR') throw new Error(`SET_SELECTION: ${s.message}`);
    }, col);
    await settle(page);
}

test.describe('inserted picture size (#720)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    test('a small picture keeps its natural size instead of being blown up to 6 in', async ({
        page,
    }) => {
        await insertPng(page, RED, { width: 120, height: 80 });
        const [img] = await waitForImages(page, 1);
        expect(img!.width_emu).toBe(120 * PX);
        expect(img!.height_emu).toBe(80 * PX);
    });

    test('a picture wider than the text column is shrunk to the column, keeping its aspect', async ({
        page,
    }) => {
        const column = await columnEmu(page);
        await insertPng(page, RED, { width: 2000, height: 1000 });
        const [img] = await waitForImages(page, 1);
        expect(img!.width_emu).toBe(column);
        expect(Math.abs(img!.height_emu * 2 - column)).toBeLessThanOrEqual(2);
        /* Never wider than the column on the page either. */
        expect(img!.width_emu).toBeLessThan(2000 * PX);
    });

    /* Issue #1198 — shrunk to the width of the text alone, its lower third
     * lay below the edge of the paper: on no page, and in no PDF. */
    test('a phone\'s screenshot, higher than the page, is all on the page', async ({ page }) => {
        const evt = await dispatch(page, { type: 'MOVE_CARET', direction: 'DocHome', extend: false });
        const g = evt.section_geometry;
        await insertPng(page, RED, { width: 1170, height: 2532 });
        const [img] = await waitForImages(page, 1);
        const text = Math.round((g.height_pt - g.margin_top_pt - g.margin_bottom_pt) * PT);
        expect(Math.abs(img!.height_emu - text)).toBeLessThanOrEqual(PX);
        expect(Math.abs(img!.width_emu / img!.height_emu - 1170 / 2532)).toBeLessThan(0.001);
        const paper = (await page.locator('.editor-page canvas').first().boundingBox())!;
        const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
        expect((img!.rect.y + img!.rect.h) / dpr).toBeLessThan(paper.height);
    });

    test('"Original size" keeps a wide picture at its natural size', async ({ page }) => {
        await originalSize(page);
        await insertPng(page, RED, { width: 2000, height: 1000 });
        const [img] = await waitForImages(page, 1);
        expect(img!.width_emu).toBe(2000 * PX);
        expect(img!.height_emu).toBe(1000 * PX);
    });

    test('a picture inserted into a narrow table cell is fitted to the cell', async ({ page }) => {
        const column = await columnEmu(page);
        await caretInNarrowCell(page, 3);
        await insertPng(page, RED, { width: 400, height: 200 });
        const [img] = await waitForImages(page, 1);
        /* Its paragraph is the cell's, not the body's. */
        const inCell = await page.evaluate(async () => {
            const evt = await (window as any).__dispatch({ type: 'GET_IMAGE_RECTS' });
            return (evt.images[0].path.steps as Array<{ kind: string }>).some(
                (s) => s.kind === 'CELL',
            );
        });
        expect(inCell).toBe(true);
        /* Issues #754 / #939 - the 1 x 8 table spans the text column with its
           lines, so its grid columns add up to it less the outer halves of two
           0.5 pt lines (A4: 9 026 - 10 twips): the fourth runs from 3/8 to 4/8
           of that (3 381 .. 4 508), less the 108 + 108 twips of cell margin. */
        const grid = Math.floor(column / 635) - 10;
        const edge = (i: number) => Math.floor((grid * i) / 8);
        const cellContentTwips = edge(4) - edge(3) - 216;
        expect(img!.width_emu).toBe(cellContentTwips * 635);
        expect(img!.width_emu).toBeLessThan(column / 8);
        expect(Math.abs(img!.height_emu * 2 - img!.width_emu)).toBeLessThanOrEqual(2);
    });

    test('a small picture in that cell keeps its natural size', async ({ page }) => {
        await caretInNarrowCell(page, 0);
        await insertPng(page, RED, { width: 20, height: 10 });
        const [img] = await waitForImages(page, 1);
        expect(img!.width_emu).toBe(20 * PX);
        expect(img!.height_emu).toBe(10 * PX);
    });

    test('a 300-dpi PNG is inserted at its declared density', async ({ page }) => {
        /* 11 811 px / m = 300 dpi: 1 200 x 600 px is 4 x 2 in. At 96 dpi it
           would be 12.5 in wide and be shrunk to the column instead. */
        await insertPng(page, RED, { width: 1200, height: 600, pixelsPerMeter: 11_811 });
        const [img] = await waitForImages(page, 1);
        expect(Math.abs(img!.width_emu - 4 * 914_400)).toBeLessThan(400);
        expect(Math.abs(img!.height_emu - 2 * 914_400)).toBeLessThan(200);
    });
});
