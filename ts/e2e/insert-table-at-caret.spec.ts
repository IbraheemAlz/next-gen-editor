import { test, expect, type Page } from '@playwright/test';
import { boot, burst, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { pixels } from './helpers/images';
import { pickTableSize } from './helpers/tables';

/* The toolbar's Insert Table and Enter above a table, against Word for the
 * web (oracle epic #733; `.agent-scratch/oracle/RESULTS.md`).
 *
 * - #600 (F5): Insert Table at the caret. A caret inside a paragraph's text
 *   splits it (`Af|ter` -> `Af` / table / `ter`); at a paragraph's start the
 *   table goes above it. The engine resolves the position from its own live
 *   caret (`INSERT_TABLE_AT_CARET`), so a click followed at once by the
 *   toolbar inserts at the CLICKED caret - the shell used to read its lagging
 *   selection mirror (pinned with a `burst`).
 * - #754: the new table's grid spans the text column (it was three quarters
 *   of it: what the saved file told Word, and what a picture in a cell was
 *   fitted to).
 * - #771 (F1 / F5 / F6): the new cells, a Tab-added row and a nested table
 *   type in the insertion point's formatting (28 pt), not the default size.
 * - #779 (J7): a table inserted from a right-to-left paragraph is a
 *   right-to-left table - its first cell on the right, Tab moving leftwards.
 * - #759 (D4): Enter at the very start of a table that starts the document
 *   inserts an empty paragraph ABOVE the table instead of splitting the cell.
 *
 * Every action under test is a real toolbar click, a real key on the hidden
 * textarea or a real pointer press on the page canvas. `__dispatch` only
 * READS (`SAVE_DOCX` for the structure) and, for the race, reads the target's
 * caret rect. Selection state is the engine's own `SELECTION_CHANGED`
 * stream; painted geometry is the worker-side pixel read-back (headless
 * Chrome never composites the interactive canvas). */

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
    caret: { x: number; y: number; w: number; h: number };
    attrs_at_caret: { font_size?: number };
}

const at = (p: Pos): string =>
    p.path.steps.map((s) => (s.kind === 'BLOCK' ? `B${s.idx}` : `C${s.row},${s.col}`)).join('/') +
    `@${p.offset}`;

async function watchSelection(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        w.__lastSel = undefined;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__lastSel = e;
        });
    });
}

/** The engine's latest selection, after every command already posted. */
async function lastSel(page: Page): Promise<Sel> {
    await settle(page);
    const sel = await page.evaluate(() => (window as any).__lastSel);
    expect(sel, 'a SELECTION_CHANGED was observed').toBeTruthy();
    return sel as Sel;
}

async function caretPos(page: Page): Promise<string> {
    const sel = await lastSel(page);
    expect(at(sel.range.start), 'the selection is collapsed').toBe(at(sel.range.end));
    return at(sel.range.end);
}

async function press(page: Page, key: string, times = 1): Promise<void> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
    await settle(page);
}

async function insertTable(page: Page): Promise<void> {
    await pickTableSize(page);
    await settle(page);
    await page.locator(INPUT).focus();
}

/** Start from an empty document with the hidden input focused. */
async function emptyDocument(page: Page): Promise<void> {
    await boot(page);
    await watchSelection(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Backspace');
    await settle(page);
}

/* ---- the saved document ------------------------------------------------ */

type Block = { p: string } | { tbl: Block[][][] };

/** `word/document.xml`'s body as a block tree (paragraph text, tables of
 *  rows of cells of blocks, at any depth). */
function parseBody(xml: string): Block[] {
    const body = xml.slice(xml.indexOf('<w:body'), xml.lastIndexOf('</w:body>'));
    const root: Block[] = [];
    const blocks: Block[][] = [root];
    const tables: Block[][][][] = [];
    let para: { p: string } | null = null;
    let inText = false;
    const tag = /<(\/?)w:(tbl|tr|tc|p|t)(?=[\s/>])[^>]*?(\/?)>|([^<]+)|<[^>]*>/g;
    for (const m of body.matchAll(tag)) {
        const [, close, name, selfClose, text] = m;
        if (text !== undefined) {
            if (inText && para) para.p += text;
            continue;
        }
        if (!name) continue;
        const top = blocks[blocks.length - 1]!;
        if (close) {
            if (name === 't') inText = false;
            else if (name === 'p') para = null;
            else if (name === 'tc') blocks.pop();
            else if (name === 'tbl') tables.pop();
        } else if (name === 'p') {
            para = { p: '' };
            top.push(para);
            if (selfClose) para = null;
        } else if (name === 't') {
            inText = !selfClose;
        } else if (name === 'tbl') {
            const rows: Block[][][] = [];
            top.push({ tbl: rows });
            tables.push(rows);
        } else if (name === 'tr') {
            tables[tables.length - 1]!.push([]);
        } else if (name === 'tc') {
            const rows = tables[tables.length - 1]!;
            const cell: Block[] = [];
            rows[rows.length - 1]!.push(cell);
            blocks.push(cell);
        }
    }
    return root;
}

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

/** A block list in short form: `"text"` for a paragraph, `RxC` for a table. */
function shape(blocks: Block[]): string[] {
    return blocks.map((b) =>
        'p' in b ? JSON.stringify(b.p) : `${b.tbl.length}x${b.tbl[0]?.length ?? 0}`,
    );
}

async function savedShape(page: Page): Promise<string[]> {
    return shape(parseBody(await savedXml(page)));
}

/** Device px per point on page 0 (A4 is 595.3 pt wide). */
async function pxPerPt(page: Page): Promise<number> {
    const box = await page.locator('.editor-page[data-page-index="0"] canvas').first().boundingBox();
    if (!box) throw new Error('page 0 canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return (box.width * dpr) / 595.3;
}

/* ---- #600 --------------------------------------------------------------- */

test('Insert Table with a mid-text caret splits the paragraph; at a paragraph start it goes above (#600)', async ({
    page,
}) => {
    await emptyDocument(page);
    await page.keyboard.type('Before');
    await page.keyboard.press('Enter');
    await page.keyboard.type('After');
    await press(page, 'ArrowLeft', 3);
    expect(await caretPos(page), 'the caret is between Af|ter').toBe('B1@2');

    await insertTable(page);
    expect(await caretPos(page), 'the caret is in the first cell').toBe('B2/C0,0/B0@0');
    expect(await savedShape(page)).toEqual(['"Before"', '"Af"', '3x3', '"ter"']);

    /* Undo puts `After` back (and the caret where it was); Home, then the
       toolbar: the table goes ABOVE the paragraph, nothing is split. */
    await press(page, 'Control+Z');
    expect(await savedShape(page)).toEqual(['"Before"', '"After"']);
    await press(page, 'Home');
    expect(await caretPos(page)).toBe('B1@0');
    await insertTable(page);
    expect(await caretPos(page)).toBe('B1/C0,0/B0@0');
    expect(await savedShape(page)).toEqual(['"Before"', '3x3', '"After"']);
});

test('a click followed at once by the toolbar inserts at the CLICKED caret (#600 race)', async ({
    page,
}) => {
    await emptyDocument(page);
    await page.keyboard.type('Before');
    await page.keyboard.press('Enter');
    await page.keyboard.type('After');
    await settle(page);
    /* The click target: the engine's caret rect for `Af|ter` (read with a
       SET_SELECTION), then the caret is parked at the document start so only
       the click can move it there. */
    const target = await page.evaluate(async () => {
        const pos = { path: { steps: [{ kind: 'BLOCK', idx: 1 }] }, offset: 2 };
        const sel = await window.__dispatch({
            type: 'SET_SELECTION',
            range: { start: pos, end: pos },
            caret: pos,
        });
        const home = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
        await window.__dispatch({ type: 'SET_SELECTION', range: { start: home, end: home }, caret: home });
        return sel.caret as { x: number; y: number; h: number };
    });
    expect(await caretPos(page)).toBe('B0@0');
    /* The press and the toolbar click in ONE task: no engine reply lands
       between them, so the shell's mirror still says B0@0. */
    await burst(page, [
        { pointerdown: { x: target.x, y: target.y + target.h / 2 } },
        { pointerup: true },
        { click: 'button.nge-itable' },
        { click: '[data-size="3x3"]' },
    ]);
    expect(await savedShape(page), 'split at the clicked caret, not after `Before`').toEqual([
        '"Before"',
        '"Af"',
        '3x3',
        '"ter"',
    ]);
});

/* ---- #754 --------------------------------------------------------------- */

test('the toolbar table spans the text column (#754)', async ({ page }) => {
    await emptyDocument(page);
    await insertTable(page);
    const sel = (await lastSel(page)) as Sel & {
        section_geometry: { width_pt: number; margin_left_pt: number; margin_right_pt: number };
    };
    const g = sel.section_geometry;
    const columnPt = g.width_pt - g.margin_left_pt - g.margin_right_pt;
    /* The grid: three equal columns that add up to the column without the
       outer halves of the 0.5 pt lines (#939: 10 twips, as Word writes it).
       It used to add up to 6 765 twips (338 pt, three quarters of the column)
       - what the saved `<w:tblGrid>` told Word, and what a picture in a cell
       was fitted to (#720). */
    const cols = [...(await savedXml(page)).matchAll(/<w:gridCol w:w="(\d+)"/g)].map((m) =>
        Number(m[1]),
    );
    expect(cols).toHaveLength(3);
    const total = cols.reduce((a, b) => a + b, 0);
    expect(total).toBeGreaterThan(columnPt * 20 - 14);
    expect(total).toBeLessThanOrEqual(Math.round(columnPt * 20) - 10);

    /* Painted: the table's right border sits on the right margin (a scan
       across the first row's middle finds its last vertical line there).
       Our autofit already stretched the stale grid to the column on screen,
       so this pins that the real grid keeps it there. */
    const s = await pxPerPt(page);
    const y = Math.round(sel.caret.y + sel.caret.h / 2);
    const x0 = Math.round(300 * s);
    const x1 = Math.round(590 * s);
    const line = Array.from({ length: x1 - x0 }, (_, i) => ({ x: x0 + i, y }));
    await expect
        .poll(
            async () => {
                const px = await pixels(page, line);
                let last = -1;
                px.forEach((p, i) => {
                    if (p && p[3] > 0 && Math.max(p[0], p[1], p[2]) < 200) last = i;
                });
                return last < 0 ? -1 : Math.round((x0 + last) / s);
            },
            { message: 'the right border is on the right margin (pt)', timeout: 15_000 },
        )
        .toBeGreaterThanOrEqual(Math.floor(g.margin_left_pt + columnPt) - 2);
});

/* ---- #771 --------------------------------------------------------------- */

test('new cells, a Tab-added row and a nested table type in the insertion point\'s 28 pt (#771)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await emptyDocument(page);
    await page.keyboard.type('After');
    await press(page, 'Control+A');
    const size = page.getByRole('spinbutton', { name: 'Font size (pt)' });
    await size.fill('28');
    await size.press('Enter');
    await settle(page);
    await page.locator(INPUT).focus();
    await press(page, 'End');
    expect((await lastSel(page)).attrs_at_caret.font_size).toBe(28);

    await insertTable(page);
    await page.keyboard.type('a');
    expect((await lastSel(page)).attrs_at_caret.font_size, 'the new cell types at 28 pt').toBe(28);

    /* Tab to the last cell, then Tab again: a new row. */
    await press(page, 'Tab', 8);
    expect(await caretPos(page)).toBe('B1/C2,2/B0@0');
    await press(page, 'Tab');
    expect(await caretPos(page), 'Tab in the last cell adds a row').toBe('B1/C3,0/B0@0');
    await page.keyboard.type('N');
    expect((await lastSel(page)).attrs_at_caret.font_size, 'the new row types at 28 pt').toBe(28);

    /* A table nested in that cell types at 28 pt too. */
    await insertTable(page);
    expect(await caretPos(page)).toBe('B1/C3,0/B1/C0,0/B0@0');
    await page.keyboard.type('n');
    expect((await lastSel(page)).attrs_at_caret.font_size, 'the nested table types at 28 pt').toBe(
        28,
    );
});

/* ---- #779 --------------------------------------------------------------- */

test('a table inserted from a right-to-left paragraph is right-to-left (#779)', async ({ page }) => {
    await emptyDocument(page);
    await page.keyboard.type('abc');
    await (await ribbonTool(page, 'Home', 'Right to left')).click();
    await page.locator(INPUT).focus();
    await press(page, 'End');

    await insertTable(page);
    const first = (await lastSel(page)).caret.x;
    expect(await caretPos(page)).toBe('B1/C0,0/B0@0');
    await press(page, 'Tab');
    const second = (await lastSel(page)).caret.x;
    expect(await caretPos(page)).toBe('B1/C0,1/B0@0');
    expect(second, 'Tab moves LEFT: the first cell is on the right').toBeLessThan(first - 20);
    await press(page, 'Tab', 2);
    expect(await caretPos(page)).toBe('B1/C1,0/B0@0');
    const wrapped = (await lastSel(page)).caret.x;
    expect(Math.abs(wrapped - first), 'the next row starts on the right again').toBeLessThan(4);

    const xml = await savedXml(page);
    expect(xml).toContain('<w:bidiVisual/>');
    const cell = xml.slice(xml.search(/<w:tc[\s>]/), xml.indexOf('</w:tc>'));
    expect(cell, 'the cell paragraphs are right-to-left').toMatch(/<w:bidi(\/| w:val="(1|true|on)")/);
});

/* ---- #759 --------------------------------------------------------------- */

test('Enter at the start of a table that starts the document adds a paragraph above it (#759)', async ({
    page,
}) => {
    await emptyDocument(page);
    await insertTable(page);
    /* Delete in the empty paragraph above the table removes it: the table
       starts the document. */
    await press(page, 'Control+Home');
    expect(await caretPos(page)).toBe('B0@0');
    await press(page, 'Delete');
    expect(await caretPos(page)).toBe('B0/C0,0/B0@0');
    await page.keyboard.type('c11');
    expect((await savedShape(page))[0]).toBe('3x3');

    await press(page, 'Control+Home');
    expect(await caretPos(page)).toBe('B0/C0,0/B0@0');
    await press(page, 'Enter');
    expect(await caretPos(page), 'the caret is in a new paragraph above the table').toBe('B0@0');
    await page.keyboard.type('T');
    const body = parseBody(await savedXml(page));
    expect(shape(body)).toEqual(['"T"', '3x3', '""']);
    const t = body[1] as { tbl: Block[][][] };
    expect(shape(t.tbl[0]![0]!), 'c11 is untouched (the cell was not split)').toEqual(['"c11"']);
});
