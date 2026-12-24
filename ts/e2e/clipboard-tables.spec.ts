import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { pickTableSize } from './helpers/tables';

/* Issues #617 / #810 — a selection that crosses containers survives the
 * clipboard, through the REAL UI.
 *
 * Ctrl+X over a whole table and Ctrl+V used to bring back ONE cell: the
 * clipboard's `text/plain` carried every cell, but `text/html` — which a
 * paste prefers — only the first paragraph the selection touched.
 *
 *  - a table selected whole, with merged cells and borders, cut and pasted
 *    back: every cell, merge and border, where it was;
 *  - body text and the rows a Shift+click reaches: both parts;
 *  - a 2 x 2 cell rectangle: a 2 x 2 table;
 *  - a right-to-left table with Arabic text: still right-to-left;
 *  - Delete beside a merged cell clears the selected cells and no other
 *    (#810: grid columns, not cell indices).
 *
 * Each step undoes on its own. Every gesture under test is a real mouse
 * drag / click on the page canvas (`pointer.ts`), a real key on the hidden
 * textarea, a toolbar button or a context-menu item. `__dispatch` only
 * READS: a caret rect for a click target, and the borders the engine
 * reports for a cell (`SELECTION_CHANGED.cell_properties`), after which
 * the caret is parked where the gesture under test does not depend on it.
 * The document is the accessibility mirror (valid under headless Chrome). */

test.use({ viewport: { width: 1280, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';
const LATIN = ['a1', 'a2', 'a3', 'b1', 'b2', 'b3', 'c1', 'c2', 'c3'];
const ARABIC = ['ألف', 'باء', 'تاء', 'ثاء', 'جيم', 'حاء', 'خاء', 'دال', 'ذال'];

interface Point {
    x: number;
    y: number;
}

/** A body block in the mirror: a paragraph's text, or a table's rows; a
 *  merged cell reads `text{rows x columns}`, a cell's paragraphs join with
 *  `|`. */
type Shown = string | string[][];

async function body(page: Page): Promise<Shown[]> {
    await settle(page);
    return page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror');
        if (!root) throw new Error('no a11y mirror');
        return [...root.querySelectorAll(':scope > p, :scope > table')].map((el) => {
            if (!(el instanceof HTMLTableElement)) return el.textContent ?? '';
            return [...el.rows].map((tr) =>
                [...tr.cells].map((td) => {
                    const text = [...td.children].map((p) => p.textContent ?? '').join('|');
                    const r = td.getAttribute('aria-rowspan') ?? '1';
                    const c = td.getAttribute('aria-colspan') ?? '1';
                    return r === '1' && c === '1' ? text : `${text}{${r}x${c}}`;
                }),
            );
        });
    });
}

const grid = (cells: string[]): string[][] => [0, 3, 6].map((i) => cells.slice(i, i + 3));

/** Boot; `before`, the toolbar's 3 x 3 table filled with Tab, `after`. */
async function tableDoc(page: Page, before: string, cells: string[], after: string): Promise<void> {
    await boot(page);
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type(before);
    await pickTableSize(page);
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(9);
    await input.focus();
    for (const [i, text] of cells.entries()) {
        await page.keyboard.type(text);
        if (i < 8) await page.keyboard.press('Tab');
    }
    await page.keyboard.press('Control+End');
    await page.keyboard.type(after);
}

interface CellRead {
    point: Point;
    borders: unknown;
    /** The cell's table is right-to-left (`<w:bidiVisual/>`). */
    rtl: boolean;
}

/** The engine's view of the caret at `offset` in block `block` (in cell
 *  `cell` of it, by cell index): a client point on it, the cell's borders
 *  and its table's direction. The caret is parked at the end of the document afterwards. */
async function read(
    page: Page,
    block: number,
    offset: number,
    cell?: [number, number],
): Promise<CellRead> {
    const got = await page.evaluate(
        async ({ block, offset, cell }) => {
            const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
            const steps: unknown[] = [{ kind: 'BLOCK', idx: block }];
            if (cell) {
                steps.push({ kind: 'CELL', row: cell[0], col: cell[1] }, { kind: 'BLOCK', idx: 0 });
            }
            const p = { path: { steps }, offset };
            const e = await d({ type: 'SET_SELECTION', range: { start: p, end: p }, caret: p });
            if (e.type !== 'SELECTION_CHANGED') throw new Error(e.type);
            await d({ type: 'MOVE_CARET', direction: 'DocEnd', extend: false });
            return { caret: e.caret, cell: e.cell_properties };
        },
        { block, offset, cell },
    );
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const { x, y, h } = got.caret as { x: number; y: number; h: number };
    return {
        point: { x: box.x + x / dpr, y: box.y + (y + h / 2) / dpr },
        borders: got.cell?.borders,
        rtl: got.cell?.table_bidi_visual === true,
    };
}

async function pointAt(
    page: Page,
    block: number,
    offset: number,
    cell?: [number, number],
): Promise<Point> {
    return (await read(page, block, offset, cell)).point;
}

/** Drag the mouse from `from` to `to`: a selection of `cells` cells. */
async function drag(page: Page, from: Point, to: Point, cells: number): Promise<void> {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move((from.x + to.x) / 2, (from.y + to.y) / 2, { steps: 4 });
    await page.mouse.move(to.x, to.y, { steps: 4 });
    await page.mouse.up();
    await settle(page);
    await expect(page.locator('.selection-rect')).toHaveCount(cells);
}

/** Select from cell `from` to cell `to` and merge them (context menu). */
async function merge(
    page: Page,
    from: [number, number],
    to: [number, number],
): Promise<void> {
    const a = await pointAt(page, 1, 1, from);
    const b = await pointAt(page, 1, 1, to);
    await drag(page, a, b, 2);
    await page.mouse.click(b.x, b.y, { button: 'right' });
    await page.getByRole('menuitem', { name: 'Merge cells' }).click();
    await settle(page);
}

/** Put `marker` on the clipboard, press `key`, and wait for its write. */
async function copyKey(page: Page, key: 'Control+c' | 'Control+x'): Promise<string> {
    await page.evaluate(() => navigator.clipboard.writeText('marker'));
    await page.keyboard.press(key);
    const plain = (): Promise<string> =>
        page.evaluate(() => navigator.clipboard.readText().catch(() => 'marker'));
    await expect.poll(plain, { timeout: 10_000 }).not.toBe('marker');
    return plain();
}

/** Press Ctrl+V and wait for `want` (the paste lands asynchronously). */
async function pasteTo(page: Page, want: Shown[]): Promise<void> {
    await page.keyboard.press('Control+v');
    await expect.poll(() => body(page), { timeout: 10_000 }).toEqual(want);
}

async function undoTo(page: Page, want: Shown[]): Promise<void> {
    await page.keyboard.press('Control+z');
    expect(await body(page)).toEqual(want);
}

test.beforeEach(async ({ context }) => {
    test.setTimeout(120_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
});

test('a whole table with merged cells, cut and pasted back, is the table', async ({ page }) => {
    await tableDoc(page, 'Before', LATIN, 'After');
    await merge(page, [0, 0], [1, 0]);
    await merge(page, [2, 1], [2, 2]);
    const TABLE = [['a1|b1{2x1}', 'a2', 'a3'], ['b2', 'b3'], ['c1', 'c2|c3{1x2}']];
    expect(await body(page)).toEqual(['Before', TABLE, 'After']);

    /* The visible cells by cell index: a covered one keeps its index. */
    const CELLS: [number, number][] = [
        [0, 0],
        [0, 1],
        [0, 2],
        [1, 1],
        [1, 2],
        [2, 0],
        [2, 1],
    ];
    const borders = async (): Promise<unknown[]> => {
        const out = [];
        for (const cell of CELLS) out.push((await read(page, 1, 0, cell)).borders);
        return out;
    };
    const drawn = await borders();
    expect(JSON.stringify(drawn[0])).toContain('size_eighth_pt');

    const first = await pointAt(page, 1, 1, [0, 0]);
    const last = await pointAt(page, 1, 1, [2, 1]);
    await drag(page, first, last, 7);
    const plain = await copyKey(page, 'Control+x');
    for (const text of LATIN) expect(plain).toContain(text);
    await expect.poll(() => body(page)).toEqual(['Before', 'After']);

    await pasteTo(page, ['Before', TABLE, 'After']);
    /* The caret is behind the table. */
    await page.keyboard.type('>');
    expect(await body(page)).toEqual(['Before', TABLE, '>After']);
    await undoTo(page, ['Before', TABLE, 'After']);
    expect(await borders()).toEqual(drawn);

    await undoTo(page, ['Before', 'After']);
    await undoTo(page, ['Before', TABLE, 'After']);
});

test('body text and the table rows it runs into come back together', async ({ page }) => {
    await tableDoc(page, 'Before', LATIN, 'After');
    const [r1, r2, r3] = grid(LATIN);
    const text = await pointAt(page, 0, 3);
    const b2 = await pointAt(page, 1, 1, [1, 1]);
    await page.mouse.click(text.x, text.y);
    await page.keyboard.down('Shift');
    await page.mouse.click(b2.x, b2.y);
    await page.keyboard.up('Shift');
    await settle(page);

    /* The selection snapped to rows a and b (#615). */
    expect(await copyKey(page, 'Control+x')).toBe('ore\na1\ta2\ta3\nb1\tb2\tb3');
    await expect.poll(() => body(page)).toEqual(['Bef', [r3], 'After']);
    /* Two tables never touch: an empty paragraph keeps them apart. */
    await pasteTo(page, ['Before', [r1!, r2!], '', [r3!], 'After']);
    await undoTo(page, ['Bef', [r3!], 'After']);
    await undoTo(page, ['Before', grid(LATIN), 'After']);
});

test('a 2 x 2 cell rectangle pastes as a 2 x 2 table', async ({ page }) => {
    await tableDoc(page, 'Before', LATIN, 'After');
    const whole = ['Before', grid(LATIN), 'After'];
    const from = await pointAt(page, 1, 1, [0, 1]);
    const to = await pointAt(page, 1, 1, [1, 2]);
    await drag(page, from, to, 4);
    expect(await copyKey(page, 'Control+c')).toBe('a2\ta3\nb2\tb3');
    expect(await body(page)).toEqual(whole);

    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    const SQUARE = [
        ['a2', 'a3'],
        ['b2', 'b3'],
    ];
    await pasteTo(page, [...whole, SQUARE, '']);
    await undoTo(page, [...whole, '']);

    /* Into a cell: a nested table, the cell's own text kept. */
    const c3 = await pointAt(page, 1, 2, [2, 2]);
    await page.mouse.click(c3.x, c3.y);
    await settle(page);
    await page.keyboard.press('End');
    /* The mirror skips a nested table (#198) but shows the paragraph the
       paste leaves behind it; the text is read back below. */
    await pasteTo(page, ['Before', [...grid(LATIN).slice(0, 2), ['c1', 'c2', 'c3|']], 'After', '']);
    const plain = await page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        return (await d({ type: 'GET_SELECTION_AS_CLIPBOARD', include_docx: false })).plain;
    });
    expect(plain).toContain('c1\tc2\tc3 a2\ta3\nb2\tb3');
    await undoTo(page, [...whole, '']);
});

test('a right-to-left table with Arabic text, cut and pasted back', async ({ page }) => {
    await tableDoc(page, 'قبل', ARABIC, 'بعد');
    const whole = ['قبل', grid(ARABIC), 'بعد'];
    expect(await body(page)).toEqual(whole);

    const { point: first, rtl } = await read(page, 1, 1, [0, 0]);
    expect(rtl, 'inserted from an Arabic paragraph (#779)').toBe(true);
    const last = await pointAt(page, 1, 1, [2, 2]);
    expect(first.x, 'the first column is on the right').toBeGreaterThan(last.x);
    await drag(page, first, last, 9);
    expect(await copyKey(page, 'Control+x')).toBe(
        grid(ARABIC)
            .map((r) => r.join('\t'))
            .join('\n'),
    );
    await expect.poll(() => body(page)).toEqual(['قبل', 'بعد']);
    await pasteTo(page, whole);
    const again = await read(page, 1, 1, [0, 0]);
    expect(again.rtl).toBe(true);
    expect(again.point.x).toBeCloseTo(first.x, 0);
    await undoTo(page, ['قبل', 'بعد']);
    await undoTo(page, whole);

    /* Its left half: columns 2 and 3, still right-to-left. */
    const from = await pointAt(page, 1, 1, [0, 1]);
    const to = await pointAt(page, 1, 1, [1, 2]);
    await drag(page, from, to, 4);
    await copyKey(page, 'Control+c');
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    const HALF = [
        ['باء', 'تاء'],
        ['جيم', 'حاء'],
    ];
    await pasteTo(page, [...whole, HALF, '']);
    expect((await read(page, 3, 1, [0, 0])).rtl).toBe(true);
    await undoTo(page, [...whole, '']);
});

test('#810: Delete beside a merged cell clears the selected cells and no other', async ({
    page,
}) => {
    await tableDoc(page, 'Before', LATIN, 'After');
    await merge(page, [0, 0], [0, 1]);
    const TABLE = [['a1|a2{1x2}', 'a3'], ['b1', 'b2', 'b3'], ['c1', 'c2', 'c3']];
    expect(await body(page)).toEqual(['Before', TABLE, 'After']);
    const point = (row: number, cell: number): Promise<Point> => pointAt(page, 1, 1, [row, cell]);

    /* The column beside the merged cell: `a3` and `b3`. */
    const [a3, b3] = [await point(0, 1), await point(1, 2)];
    await drag(page, a3, b3, 2);
    await page.keyboard.press('Delete');
    expect(await body(page)).toEqual([
        'Before',
        [['a1|a2{1x2}', ''], ['b1', 'b2', ''], TABLE[2]],
        'After',
    ]);
    await undoTo(page, ['Before', TABLE, 'After']);

    /* The merged cell and the two under it: `a3` is outside. */
    const [a1, b2] = [await point(0, 0), await point(1, 1)];
    await drag(page, a1, b2, 3);
    await page.keyboard.press('Delete');
    expect(await body(page)).toEqual([
        'Before',
        [['{1x2}', 'a3'], ['', '', 'b3'], TABLE[2]],
        'After',
    ]);
    await undoTo(page, ['Before', TABLE, 'After']);
});
