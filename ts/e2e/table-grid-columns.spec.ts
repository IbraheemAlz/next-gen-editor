import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { openFile } from './helpers/files';
import { expectNoMessage, toast } from './helpers/messages';
import { pickTableSize } from './helpers/tables';

/* Issues #484 and #175 — the table context menu acts on the cell the user
 * clicked, through the REAL UI. Issues #641 / #642 / #634 / #635 (bottom of
 * the file) — what those commands do to the table's shape: column widths,
 * no-op edits, vertical merges through row commands, the last row / column.
 *
 * #484: every table command takes GRID columns (the `<w:tblGrid>` index),
 *   and the menu takes the clicked cell's grid region from the engine
 *   (`SELECTION_CHANGED.cell_properties.address`). Before, the menu sent
 *   the caret path's CELL index: right of a horizontally merged cell the
 *   two differ, so "Insert column right" on `c1` (cell index 1, grid
 *   column 2) inserted the new column left of `c2` / `c3` in the rows
 *   below, and a cell rectangle drawn over a merged cell was refused (or
 *   merged other cells than the ones highlighted).
 * #175: right-clicking in a table NESTED in a cell acts on that nested
 *   table (before, the menu resolved the OUTER table, and the engine
 *   refused nested paths anyway).
 *
 * Every action under test is a real mouse click (left, shift, right) on the
 * page canvas (`pointer.ts`), a real key on the hidden textarea, a toolbar
 * button or a context-menu item. `__dispatch` is used only to READ: the
 * engine's caret rect for a click target (a SET_SELECTION, after which the
 * caret is parked at the document start so only the click can bring it
 * back) and `SAVE_DOCX` for the nested table's structure. The top-level
 * table's grid is the accessibility mirror (`.a11y-mirror`, one
 * `<td data-row data-col>` per visible cell — `data-col` is the cell's
 * first GRID column since #484, `aria-colspan` / `aria-rowspan` its merge). */

declare global {
    interface Window {
        __dispatch: (cmd: unknown) => Promise<any>;
    }
}

test.use({ viewport: { width: 1280, height: 1400 } });

const INPUT = 'textarea[data-nge-hidden-input]';

type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };

interface Pos {
    path: { steps: Step[] };
    offset: number;
}

interface Sel {
    range: { start: Pos; end: Pos };
    selection_kind: { kind: string } & Record<string, unknown>;
}

const B = (idx: number): Step => ({ kind: 'BLOCK', idx });
const C = (row: number, col: number): Step => ({ kind: 'CELL', row, col });
const LABEL = (r: number, c: number): string => `${'abc'[c]}${r + 1}`;

/** Compact `B1/C0,1/B0@2` rendering of a position, for readable failures. */
function at(p: Pos): string {
    const steps = p.path.steps
        .map((s) => (s.kind === 'BLOCK' ? `B${s.idx}` : `C${s.row},${s.col}`))
        .join('/');
    return `${steps}@${p.offset}`;
}

/** Record every `SELECTION_CHANGED` the engine answers (read-only). */
async function watchSelection(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        w.__lastSel = undefined;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__lastSel = e;
        });
    });
}

async function selection(page: Page): Promise<Sel> {
    await settle(page);
    const sel = await page.evaluate(() => (window as any).__lastSel);
    expect(sel, 'a SELECTION_CHANGED was observed').toBeTruthy();
    return sel as Sel;
}

async function caretPos(page: Page): Promise<string> {
    const sel = await selection(page);
    expect(at(sel.range.start), 'the selection is collapsed').toBe(at(sel.range.end));
    return at(sel.range.end);
}

/** The client point of the engine's caret rect at `offset` in the paragraph
 *  at `steps` (read with a SET_SELECTION; the caret is then parked at the
 *  document start, so only a real click can move it back there). */
async function pointOf(page: Page, steps: Step[], offset: number): Promise<{ x: number; y: number }> {
    const caret = await page.evaluate(
        async ({ steps, offset }) => {
            const pos = { path: { steps }, offset };
            const sel = await window.__dispatch({
                type: 'SET_SELECTION',
                range: { start: pos, end: pos },
                caret: pos,
            });
            if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
            const home = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
            await window.__dispatch({
                type: 'SET_SELECTION',
                range: { start: home, end: home },
                caret: home,
            });
            return sel.caret as { x: number; y: number; w: number; h: number };
        },
        { steps, offset },
    );
    expect(caret.h).toBeGreaterThan(0);
    expect(await caretPos(page)).toBe('B0@0');
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return { x: box.x + caret.x / dpr, y: box.y + (caret.y + caret.h / 2) / dpr };
}

async function click(page: Page, pt: { x: number; y: number }, shift = false): Promise<void> {
    if (shift) await page.keyboard.down('Shift');
    await page.mouse.click(pt.x, pt.y);
    if (shift) await page.keyboard.up('Shift');
    await settle(page);
}

/** Right-click at `pt` and pick `item` from the table context menu. */
async function menu(page: Page, pt: { x: number; y: number }, item: string): Promise<void> {
    await page.mouse.click(pt.x, pt.y, { button: 'right' });
    await page.getByRole('menuitem', { name: item }).click();
    await settle(page);
}

/** The mirror's top-level table as `"row,gridColumn": "p1|p2"`, with
 *  `{c2}` / `{r2}` appended for a column / row span. */
async function mirrorGrid(page: Page): Promise<Record<string, string>> {
    await settle(page);
    return page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror');
        if (!root) throw new Error('no a11y mirror');
        const out: Record<string, string> = {};
        for (const td of root.querySelectorAll<HTMLElement>(
            ':scope > table > tbody > tr > td',
        )) {
            let text = [...td.querySelectorAll(':scope > p, :scope > [role="list"] p')]
                .map((p) => p.textContent ?? '')
                .join('|');
            const cs = td.getAttribute('aria-colspan');
            const rs = td.getAttribute('aria-rowspan');
            if (cs) text += `{c${cs}}`;
            if (rs) text += `{r${rs}}`;
            out[`${td.dataset.row},${td.dataset.col}`] = text;
        }
        return out;
    });
}

/** Boot, `Intro`, the toolbar's 3 x 3 table labelled a1..c3 with Tab. */
async function labelledTable(page: Page): Promise<void> {
    await boot(page);
    await watchSelection(page);
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Intro');
    await pickTableSize(page);
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(9);
    await input.focus();
    for (let r = 0; r < 3; r++) {
        for (let c = 0; c < 3; c++) {
            await page.keyboard.type(LABEL(r, c));
            if (r < 2 || c < 2) await page.keyboard.press('Tab');
        }
    }
    await settle(page);
}

/** Merge `a1` and `b1`: click into a1, shift-click into b1 (a cell
 *  selection), Merge cells from the context menu. */
async function mergeA1B1(page: Page): Promise<void> {
    const a1 = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    const b1 = await pointOf(page, [B(1), C(0, 1), B(0)], 1);
    await click(page, a1);
    await click(page, b1, true);
    expect((await selection(page)).selection_kind).toMatchObject({
        kind: 'TABLE_CELLS',
        from_row: 0,
        from_col: 0,
        to_row: 0,
        to_col: 1,
    });
    await menu(page, b1, 'Merge cells');
    expect(await mirrorGrid(page)).toEqual({
        '0,0': 'a1|b1{c2}',
        '0,2': 'c1',
        '1,0': 'a2',
        '1,1': 'b2',
        '1,2': 'c2',
        '2,0': 'a3',
        '2,1': 'b3',
        '2,2': 'c3',
    });
}

test('#484: Insert column right of the cell beside a merged cell lands right of THAT cell', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await labelledTable(page);
    await mergeA1B1(page);

    /* Click c1: cell index 1 of row 0, grid column 2. */
    const c1 = await pointOf(page, [B(1), C(0, 1), B(0)], 1);
    await click(page, c1);
    expect(await caretPos(page), 'the click put the caret in c1').toBe('B1/C0,1/B0@1');
    await menu(page, c1, 'Insert column right');

    expect(await mirrorGrid(page)).toEqual({
        '0,0': 'a1|b1{c2}',
        '0,2': 'c1',
        '0,3': '',
        '1,0': 'a2',
        '1,1': 'b2',
        '1,2': 'c2',
        '1,3': '',
        '2,0': 'a3',
        '2,1': 'b3',
        '2,2': 'c3',
        '2,3': '',
    });

    /* Insert column LEFT of c1 lands between the merged cell and c1, in
       every row (between b2 and c2 below). */
    const c1Again = await pointOf(page, [B(1), C(0, 1), B(0)], 1);
    await click(page, c1Again);
    await menu(page, c1Again, 'Insert column left');
    expect(await mirrorGrid(page)).toEqual({
        '0,0': 'a1|b1{c2}',
        '0,2': '',
        '0,3': 'c1',
        '0,4': '',
        '1,0': 'a2',
        '1,1': 'b2',
        '1,2': '',
        '1,3': 'c2',
        '1,4': '',
        '2,0': 'a3',
        '2,1': 'b3',
        '2,2': '',
        '2,3': 'c3',
        '2,4': '',
    });
});

test('#484: a cell rectangle drawn over a merged cell merges exactly what it highlights', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await labelledTable(page);
    await mergeA1B1(page);

    /* Click c1, shift-click b2: the rectangle reaches the merged a1|b1
       (grid columns 0-1), so it grows to hold it whole — rows 0-1, grid
       columns 0-2. As cell indices it was columns 1-1: half the merged
       cell, refused. */
    const c1 = await pointOf(page, [B(1), C(0, 1), B(0)], 1);
    const b2 = await pointOf(page, [B(1), C(1, 1), B(0)], 1);
    await click(page, c1);
    await click(page, b2, true);
    expect((await selection(page)).selection_kind).toMatchObject({
        kind: 'TABLE_CELLS',
        from_row: 0,
        from_col: 0,
        to_row: 1,
        to_col: 2,
    });
    await menu(page, b2, 'Merge cells');
    expect(await mirrorGrid(page)).toEqual({
        '0,0': 'a1|b1|c1|a2|b2|c2{c3}{r2}',
        '2,0': 'a3',
        '2,1': 'b3',
        '2,2': 'c3',
    });
    await expectNoMessage(toast(page));
});

/* ---- #175: the context menu on a NESTED table ------------------------- */

/** The saved `word/document.xml` (a real `SAVE_DOCX`, read-only). */
async function savedXml(page: Page): Promise<string> {
    const saved = await page.evaluate(async () => {
        const evt = await window.__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED'
            ? { ok: true, bytes: Array.from(evt.bytes as Uint8Array) }
            : { ok: false, evt };
    });
    expect(saved.ok, `SAVE_DOCX must succeed: ${JSON.stringify(saved.evt)}`).toBe(true);
    return readZipEntry(new Uint8Array(saved.bytes as number[]), 'word/document.xml');
}

/** The outer table's XML split around the ONE table nested in it:
 *  `[outer before the nested table, the nested table, outer after it]`. */
function splitNested(xml: string): [string, string, string] {
    const outerStart = xml.indexOf('<w:tbl>');
    const innerStart = xml.indexOf('<w:tbl>', outerStart + 1);
    const innerEnd = xml.indexOf('</w:tbl>', innerStart) + '</w:tbl>'.length;
    const outerEnd = xml.lastIndexOf('</w:tbl>') + '</w:tbl>'.length;
    expect(outerStart, 'an outer table').toBeGreaterThanOrEqual(0);
    expect(innerStart, 'a nested table').toBeGreaterThan(outerStart);
    expect(xml.indexOf('<w:tbl>', innerStart + 1), 'one nested table').toBe(-1);
    return [
        xml.slice(outerStart, innerStart),
        xml.slice(innerStart, innerEnd),
        xml.slice(innerEnd, outerEnd),
    ];
}

const rows = (xml: string): number => xml.split('<w:tr>').length - 1 + xml.split('<w:tr ').length - 1;

test('#175: the context menu on a nested table edits the nested table', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    await watchSelection(page);
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Intro');
    await pickTableSize(page);
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(9);
    /* The caret is in the outer table's first cell: Insert > Table nests a
       3 x 3 table there (#563) and parks the caret in its first cell. */
    await pickTableSize(page);
    const nestedCell = [B(1), C(0, 0), B(1), C(0, 0), B(0)];
    expect(await caretPos(page)).toBe('B1/C0,0/B1/C0,0/B0@0');
    await input.focus();
    await page.keyboard.type('n');
    let [, inner] = splitNested(await savedXml(page));
    expect(rows(inner), 'the nested table starts 3 rows tall').toBe(3);

    /* Right-click in the nested cell -> Insert row below. */
    const n = await pointOf(page, nestedCell, 1);
    await click(page, n);
    expect(await caretPos(page)).toBe('B1/C0,0/B1/C0,0/B0@1');
    await menu(page, n, 'Insert row below');
    let before: string;
    let after: string;
    [before, inner, after] = splitNested(await savedXml(page));
    expect(rows(inner), 'the NESTED table grew a row').toBe(4);
    expect(rows(before) + rows(after), 'the outer table kept its 3 rows').toBe(3);
    await expect(page.locator('.a11y-mirror > table > tbody > tr')).toHaveCount(3);

    /* The Right-to-left toggle reads and flips the NESTED table. */
    await click(page, n);
    await page.mouse.click(n.x, n.y, { button: 'right' });
    const rtl = page.getByRole('menuitemcheckbox', { name: 'Right-to-left table' });
    await expect(rtl).toHaveAttribute('aria-checked', 'false');
    await rtl.click();
    await settle(page);
    [before, inner, after] = splitNested(await savedXml(page));
    expect(inner).toContain('<w:bidiVisual/>');
    expect(before + after).not.toContain('<w:bidiVisual');
    await click(page, n);
    await page.mouse.click(n.x, n.y, { button: 'right' });
    await expect(rtl).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('Escape');

    /* Delete table from the nested cell removes only the nested table. */
    const n2 = await pointOf(page, nestedCell, 0);
    await click(page, n2);
    await menu(page, n2, 'Delete table');
    const xml = await savedXml(page);
    expect(xml.split('<w:tbl>').length - 1, 'only the outer table is left').toBe(1);
    await expect(page.locator('.a11y-mirror > table > tbody > tr')).toHaveCount(3);
});

/* ---- #641 / #642 / #634 / #635: the shape the commands leave --------- */

/** The `<w:gridCol>` widths (twips) of the saved document's first table. */
function gridCols(xml: string): number[] {
    const grid = xml.slice(xml.indexOf('<w:tblGrid>'), xml.indexOf('</w:tblGrid>'));
    return [...grid.matchAll(/<w:gridCol w:w="(\d+)"\/>/g)].map((m) => Number(m[1]));
}

const sum = (xs: number[]): number => xs.reduce((a, b) => a + b, 0);

/** The labelled 3 x 3 table, unmerged, as the mirror reports it. */
const LABELLED: Record<string, string> = {
    '0,0': 'a1',
    '0,1': 'b1',
    '0,2': 'c1',
    '1,0': 'a2',
    '1,1': 'b2',
    '1,2': 'c2',
    '2,0': 'a3',
    '2,1': 'b3',
    '2,2': 'c3',
};

test('#641: Insert column keeps every width and takes its own from the clicked column', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await labelledTable(page);
    const before = gridCols(await savedXml(page));
    expect(before).toHaveLength(3);

    const b1 = await pointOf(page, [B(1), C(0, 1), B(0)], 1);
    await click(page, b1);
    await menu(page, b1, 'Insert column right');
    const after = gridCols(await savedXml(page));
    const half = Math.floor(before[1]! / 2);
    expect(after, 'b keeps half its width, the new column takes the rest; a and c keep theirs').toEqual([
        before[0],
        before[1]! - half,
        half,
        before[2],
    ]);
    expect(sum(after), 'the table is as wide as before').toBe(sum(before));
});

test('#642: Split cell needs a merged cell, and an unchanged Cell Properties Apply is no undo step', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await labelledTable(page);

    /* An unmerged cell has nothing to split: the item says so. */
    const c1 = await pointOf(page, [B(1), C(0, 2), B(0)], 1);
    await click(page, c1);
    await page.mouse.click(c1.x, c1.y, { button: 'right' });
    const split = page.getByRole('menuitem', { name: 'Split cell' });
    await expect(split).toBeDisabled();
    await expect(split).toHaveAttribute('title', 'Only a merged cell can be split');
    await page.keyboard.press('Escape');

    await mergeA1B1(page);
    /* Cell Properties on the merged cell, Apply without changing anything. */
    const a1 = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    await click(page, a1);
    await menu(page, a1, 'Cell Properties…');
    await page.getByRole('button', { name: 'Apply' }).click();
    await settle(page);
    /* The next Ctrl+Z undoes the MERGE: Apply recorded nothing. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    expect(await mirrorGrid(page)).toEqual(LABELLED);

    /* On a merged cell Split cell is offered, and splits it. */
    await mergeA1B1(page);
    const merged = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    await click(page, merged);
    await page.mouse.click(merged.x, merged.y, { button: 'right' });
    await expect(split).toBeEnabled();
    await split.click();
    await settle(page);
    expect(await mirrorGrid(page)).toEqual({ ...LABELLED, '0,0': 'a1|b1', '0,1': '' });
});

test('#634: row commands keep a vertically merged cell whole', async ({ page }) => {
    test.setTimeout(120_000);
    await labelledTable(page);

    /* Merge a1 and a2 vertically: click a1, shift-click a2, Merge cells. */
    const a1 = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    const a2 = await pointOf(page, [B(1), C(1, 0), B(0)], 1);
    await click(page, a1);
    await click(page, a2, true);
    expect((await selection(page)).selection_kind).toMatchObject({
        kind: 'TABLE_CELLS',
        from_row: 0,
        from_col: 0,
        to_row: 1,
        to_col: 0,
    });
    await menu(page, a2, 'Merge cells');
    const merged: Record<string, string> = { ...LABELLED, '0,0': 'a1|a2{r2}' };
    delete merged['1,0'];
    expect(await mirrorGrid(page)).toEqual(merged);

    /* Insert row below b1: the new row lands inside the merged cell, which
       grows through it (it used to be cut in two). */
    const b1 = await pointOf(page, [B(1), C(0, 1), B(0)], 1);
    await click(page, b1);
    await menu(page, b1, 'Insert row below');
    expect(await mirrorGrid(page)).toEqual({
        '0,0': 'a1|a2{r3}',
        '0,1': 'b1',
        '0,2': 'c1',
        '1,1': '',
        '1,2': '',
        '2,1': 'b2',
        '2,2': 'c2',
        '3,0': 'a3',
        '3,1': 'b3',
        '3,2': 'c3',
    });

    /* Delete row on the merged cell (its first row): the merged cell moves
       down a row with its text (it used to leave headless continuations). */
    const a = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    await click(page, a);
    await menu(page, a, 'Delete row');
    expect(await mirrorGrid(page)).toEqual({
        '0,0': 'a1|a2{r2}',
        '0,1': '',
        '0,2': '',
        '1,1': 'b2',
        '1,2': 'c2',
        '2,0': 'a3',
        '2,1': 'b3',
        '2,2': 'c3',
    });
    await expectNoMessage(toast(page));
});

test('#635: deleting the only column or the only row deletes the table', async ({ page }) => {
    test.setTimeout(120_000);
    await labelledTable(page);
    for (const col of [2, 1]) {
        const p = await pointOf(page, [B(1), C(0, col), B(0)], 1);
        await click(page, p);
        await menu(page, p, 'Delete column');
    }
    expect(await mirrorGrid(page)).toEqual({ '0,0': 'a1', '1,0': 'a2', '2,0': 'a3' });

    /* The only column: the table goes, in one undo step. */
    const a1 = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    await click(page, a1);
    await menu(page, a1, 'Delete column');
    await expect(page.locator('.a11y-mirror table')).toHaveCount(0);
    expect(await documentText(page)).not.toContain('a1');
    expect(await savedXml(page)).not.toContain('<w:tbl>');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    expect(await mirrorGrid(page)).toEqual({ '0,0': 'a1', '1,0': 'a2', '2,0': 'a3' });

    /* Rows: down to one, then the only row takes the table with it. */
    for (const row of [2, 1, 0]) {
        const p = await pointOf(page, [B(1), C(row, 0), B(0)], 1);
        await click(page, p);
        await menu(page, p, 'Delete row');
    }
    await expect(page.locator('.a11y-mirror table')).toHaveCount(0);
    expect(await documentText(page)).not.toContain('a1');
    await expectNoMessage(toast(page));
});

/* ---- #741: a table edit renumbers the list at once --------------------- */

/** The caret rect (page-local DEVICE px) at the start of the paragraph at
 *  `steps` - read with a SET_SELECTION, then parked at the document start. */
async function caretRect(page: Page, steps: Step[]): Promise<{ x: number; y: number; h: number }> {
    return page.evaluate(async (steps) => {
        const pos = { path: { steps }, offset: 0 };
        const sel = await window.__dispatch({ type: 'SET_SELECTION', range: { start: pos, end: pos }, caret: pos });
        if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
        const home = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
        await window.__dispatch({ type: 'SET_SELECTION', range: { start: home, end: home }, caret: home });
        return sel.caret as { x: number; y: number; h: number };
    }, steps);
}

/** The painted ink of the marker in front of the paragraph at `steps`: one
 *  bit per device pixel of the 76 CSS px strip left of its text. The cell's
 *  border is further out: the text is typed over the start page's 24 pt title,
 *  so "5." is wider than its 18 pt gutter and its text stands at the next tab
 *  stop, 72 pt from the cell's margin (issue #885, as in Word). */
async function markerInk(page: Page, steps: Step[]): Promise<string> {
    await settle(page);
    const c = await caretRect(page, steps);
    expect(c.h).toBeGreaterThan(0);
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const points: Array<{ x: number; y: number }> = [];
    for (let x = Math.round(c.x - 76 * dpr); x < Math.round(c.x - 2 * dpr); x++) {
        for (let y = Math.round(c.y); y < Math.round(c.y + c.h); y++) points.push({ x, y });
    }
    const px: Array<[number, number, number, number] | null> = await page.evaluate(
        (points) => (window as any).__engineClient.probePagePixels(0, points),
        points,
    );
    const bits = px.map((p) => (p !== null && p[3] > 0 && p[0] + p[1] + p[2] < 3 * 160 ? '1' : '0')).join('');
    expect(bits, 'a marker is painted there').toContain('1');
    return bits;
}

test('#741: Delete row renumbers every later list marker at once', async ({ page }) => {
    test.setTimeout(120_000);
    await labelledTable(page);
    /* Every paragraph - cells included - into ONE numbered list. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await settle(page);
    await page.getByRole('button', { name: 'Numbered list' }).click();
    /* a2 is item 5 (Intro, a1, b1, c1, a2). */
    await expect(
        page.locator('.a11y-mirror td[data-row="1"][data-col="0"] .a11y-marker'),
    ).toHaveText('5.');
    const a2 = [B(1), C(1, 0), B(0)];
    const fifth = await markerInk(page, a2);

    /* Delete row 1 (a1 b1 c1) from the context menu: a2 becomes item 2. */
    const a1 = await pointOf(page, [B(1), C(0, 0), B(0)], 1);
    await click(page, a1);
    await menu(page, a1, 'Delete row');
    const now = await markerInk(page, [B(1), C(0, 0), B(0)]);
    expect(now, 'the marker changed (it used to stay "5.")').not.toBe(fifth);
    /* Issue #758 - and the accessibility mirror reads the new number. */
    await expect(
        page.locator('.a11y-mirror td[data-row="0"][data-col="0"] .a11y-marker'),
    ).toHaveText('2.');

    /* The reference: the same document saved and re-opened, its markers
       stamped fresh by the reader. */
    const saved = await page.evaluate(async () => {
        const evt = await window.__dispatch({ type: 'SAVE_DOCX' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(evt.type);
        return Array.from(evt.bytes as Uint8Array);
    });
    /* Mark the live document (the caret is parked at its start) so the
       re-open is told apart from it: the saved bytes have no "Z". */
    await page.locator(INPUT).focus();
    await page.keyboard.type('Z');
    await expect.poll(() => documentText(page)).toContain('ZIntro');
    await openFile(page, {
        name: 'renumbered.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(saved),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).not.toContain('ZIntro');
    expect((await mirrorGrid(page))['0,0']).toBe('a2');
    expect(await markerInk(page, [B(1), C(0, 0), B(0)]), 'the marker a re-open paints').toBe(now);
});
