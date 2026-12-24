import { expect, test, type Page } from '@playwright/test';
import type { Event, TableFrame } from '@nge/core';
import { boot, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { INPUT, mirrorRows, press } from './helpers/cells';
import { openDocx, p } from './helpers/tables';

/* Issue #1175 - the lines of a table with a real mouse: the pointer that shows
 * over one, the drag that moves it, and the press that is no drag. What the
 * lines are is read off the engine (GET_TABLE_FRAMES), what a drag did off the
 * saved file. 40 CSS px are 30 pt are 600 twips. */

test.use({ viewport: { width: 1280, height: 1400 } });

const grid = (widths: number[]): string =>
    `<w:tblGrid>${widths.map((w) => `<w:gridCol w:w="${w}"/>`).join('')}</w:tblGrid>`;
const cell = (width: number, content: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="${width}" w:type="dxa"/></w:tcPr>${content}</w:tc>`;
const row = (cells: string[], pr = ''): string =>
    `<w:tr>${pr && `<w:trPr>${pr}</w:trPr>`}${cells.join('')}</w:tr>`;
/** A table with lines and fixed columns. */
const table = (widths: number[], rows: string[], pr = ''): string =>
    `<w:tbl><w:tblPr>${pr}<w:tblBorders>${['top', 'left', 'bottom', 'right', 'insideH', 'insideV']
        .map((side) => `<w:${side} w:val="single" w:sz="4" w:space="0" w:color="auto"/>`)
        .join('')}</w:tblBorders><w:tblLayout w:type="fixed"/></w:tblPr>${grid(widths)}${rows.join('')}</w:tbl>`;

const THREE = [1800, 1800, 1800];
const three = (r: number): string => row(THREE.map((w, c) => cell(w, p(`r${r}c${c}`))));

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'table.docx', storedDocx(documentXml(body)));
}

async function frames(page: Page, n = 0): Promise<TableFrame[]> {
    const evt: Event = await page.evaluate(
        (n) => (window as any).__dispatch({ type: 'GET_TABLE_FRAMES', page: n }),
        n,
    );
    if (evt.type !== 'TABLE_FRAMES') throw new Error(evt.type);
    return evt.tables;
}

/** Client coordinates of a device-px place on page `n`. */
async function on(page: Page, n: number, x: number, y: number): Promise<{ x: number; y: number }> {
    const canvas = page.locator(`.editor-page[data-page-index="${n}"] canvas`);
    const box = (await canvas.boundingBox())!;
    const ratio = await page.evaluate(() => window.devicePixelRatio || 1);
    return { x: box.x + x / ratio, y: box.y + y / ratio };
}

/** Where the line behind column `c` is in row `r`, in client px. */
async function behind(page: Page, c: number, { r = 0, n = 0, t = 0 } = {}) {
    const frame = (await frames(page, n))[t]!;
    const line = frame.rows[r]!;
    const at = line.cells.find((x) => x.to === c)!;
    return on(page, n, frame.rtl ? at.left : at.right, (line.top + line.bottom) / 2);
}

/** Where the line under row `r` is, below its first cell. */
async function under(page: Page, r: number, { n = 0, t = 0 } = {}) {
    const frame = (await frames(page, n))[t]!;
    const line = frame.rows[r]!;
    return on(page, n, (line.cells[0]!.left + line.cells[0]!.right) / 2, line.bottom);
}

/** The pointer the page shows there. */
async function pointerAt(page: Page, at: { x: number; y: number }, is: string, n = 0) {
    await page.mouse.move(at.x - 30, at.y - 9);
    await page.mouse.move(at.x, at.y);
    await expect(page.locator(`.editor-page[data-page-index="${n}"] canvas`)).toHaveCSS('cursor', is);
}

/** Drags the line at `at`, which has to show that it can be. */
async function drag(
    page: Page,
    at: { x: number; y: number },
    by: { x?: number; y?: number },
    n = 0,
): Promise<void> {
    await pointerAt(page, at, by.x === undefined ? 'row-resize' : 'col-resize', n);
    await page.mouse.down();
    await page.mouse.move(at.x + (by.x ?? 0) / 2, at.y + (by.y ?? 0) / 2, { steps: 3 });
    await page.mouse.move(at.x + (by.x ?? 0), at.y + (by.y ?? 0), { steps: 3 });
    await expect(page.locator('.table-guide')).toHaveCount(1);
    await page.mouse.up();
    await expect(page.locator('.table-guide')).toHaveCount(0);
    await settle(page);
}

/** What the saved file says of its tables. */
async function saved(page: Page): Promise<{ columns: number[]; heights: number[]; xml: string }> {
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    const all = (pattern: RegExp): number[] => [...xml.matchAll(pattern)].map((m) => Number(m[1]));
    return {
        columns: all(/<w:gridCol w:w="(\d+)"/g),
        heights: all(/<w:trHeight [^>]*w:val="(\d+)"/g),
        xml,
    };
}

/** Every number within the rounding of a pixel. */
function near(is: number[], should: number[]): void {
    expect(is).toHaveLength(should.length);
    for (const [i, n] of is.entries()) expect(Math.abs(n - should[i]!), `${is}`).toBeLessThan(16);
}

test('a line between two columns moves with the mouse, in one undo step', async ({ page }) => {
    await open(page, `${p('before')}${table(THREE, [three(0), three(1)])}${p('after')}`);
    const line = await behind(page, 0);
    await pointerAt(page, { x: line.x + 40, y: line.y }, 'text');
    await drag(page, line, { x: 40 });
    /* The pointer is on the line still, and takes it on at once. */
    await page.mouse.down();
    await page.mouse.move(line.x + 60, line.y, { steps: 4 });
    await page.mouse.up();
    await settle(page);
    near((await saved(page)).columns, [2700, 900, 1800]);

    await press(page, 'Control+z');
    near((await saved(page)).columns, [2400, 1200, 1800]);
    await press(page, 'Control+z');
    expect((await saved(page)).columns).toEqual(THREE);

    /* The last line makes the table wider. */
    await drag(page, await behind(page, 2), { x: 40 });
    near((await saved(page)).columns, [1800, 1800, 2400]);
});

test('a press on a line that is no drag goes into the text', async ({ page }) => {
    await open(page, `${p('before')}${table(THREE, [three(0), three(1)])}${p('after')}`);
    const line = await behind(page, 0, { r: 1 });
    await pointerAt(page, { x: line.x - 2, y: line.y }, 'col-resize');
    await page.mouse.down();
    await page.mouse.up();
    await page.keyboard.type('X');
    await settle(page);
    expect(await mirrorRows(page)).toEqual([
        ['r0c0', 'r0c1', 'r0c2'],
        ['r1c0X', 'r1c1', 'r1c2'],
    ]);

    /* Along the line it marks what it passes. */
    const from = await behind(page, 0, { r: 0 });
    await pointerAt(page, { x: from.x - 2, y: from.y }, 'col-resize');
    await page.mouse.down();
    await page.mouse.move(from.x - 2, line.y, { steps: 5 });
    await page.mouse.up();
    await press(page, 'Delete');
    expect(await mirrorRows(page)).toEqual([
        ['', 'r0c1', 'r0c2'],
        ['', 'r1c1', 'r1c2'],
    ]);
    expect((await saved(page)).columns).toEqual(THREE);
});

test('Escape gives a drag up', async ({ page }) => {
    await open(page, `${p('before')}${table(THREE, [three(0)])}${p('after')}`);
    const line = await behind(page, 1);
    await pointerAt(page, line, 'col-resize');
    await page.locator(INPUT).focus();
    await page.mouse.down();
    await page.mouse.move(line.x + 50, line.y, { steps: 4 });
    await expect(page.locator('.table-guide')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(page.locator('.table-guide')).toHaveCount(0);
    await page.mouse.move(line.x + 80, line.y, { steps: 2 });
    await page.mouse.up();
    await settle(page);
    expect((await saved(page)).columns).toEqual(THREE);
});

test('the line under a row makes it higher, and never lower than its text', async ({ page }) => {
    await open(page, `${p('before')}${table(THREE, [three(0), three(1)])}${p('after')}`);
    const height = async (): Promise<number> => {
        const { top, bottom } = (await frames(page))[0]!.rows[0]!;
        return bottom - top;
    };
    const before = await height();
    await drag(page, await under(page, 0), { y: 40 });
    const ratio = await page.evaluate(() => window.devicePixelRatio || 1);
    expect(Math.abs((await height()) - before - 40 * ratio)).toBeLessThan(1.5);
    expect((await saved(page)).heights).toHaveLength(1);
    await drag(page, await under(page, 0), { y: -60 });
    expect(Math.abs((await height()) - before)).toBeLessThan(1.5);
});

test('a right-to-left table, at another zoom', async ({ page }) => {
    const rows = [three(0), three(1)];
    await open(page, `${p('before')}${table(THREE, rows, '<w:bidiVisual/>')}${p('after')}`);
    const width = async (): Promise<number> =>
        (await page.locator('.editor-page canvas').first().boundingBox())!.width;
    const plain = await width();
    await page.locator('.nge-zoom__select').first().selectOption('1.25');
    await settle(page);
    await expect.poll(width).toBeGreaterThan(plain * 1.2);
    const zoom = (await width()) / plain;
    /* The first column is the rightmost: the line at its left goes left. */
    await drag(page, await behind(page, 0), { x: -40 * zoom });
    near((await saved(page)).columns, [2400, 1200, 1800]);
});

test('the lines on a further page are those of the same table', async ({ page }) => {
    /* A heading row, one that fills half the page, one that is cut by its end. */
    const lines = (n: number): string => Array.from({ length: n }, (_, i) => p(`line ${i}`)).join('');
    const widths = [2400, 2400];
    const rows = [
        row(widths.map((w, c) => cell(w, p(`head ${c}`))), '<w:tblHeader/>'),
        row([cell(2400, lines(14)), cell(2400, p('long'))]),
        row([cell(2400, lines(20)), cell(2400, p('cut'))]),
        row(widths.map((w, c) => cell(w, p(`last ${c}`)))),
    ];
    await open(page, `${table(widths, rows)}${p('after')}`);
    const [first] = await frames(page, 0);
    expect(first!.rows.at(-1)).toMatchObject({ row: 2, cut: true });
    /* The row goes on behind this part of it: no line to drag here. */
    await pointerAt(page, await under(page, first!.rows.length - 1), 'text');

    const second = page.locator('.editor-page[data-page-index="1"] canvas');
    await second.scrollIntoViewIfNeeded();
    await settle(page);
    const [next] = await frames(page, 1);
    expect(next!.rows.slice(0, 2)).toMatchObject([
        { row: 0, repeated: true },
        { row: 2, cut: false },
    ]);

    /* The copy of the heading: its line is the column's. */
    await drag(page, await behind(page, 0, { n: 1 }), { x: 40 }, 1);
    near((await saved(page)).columns, [3000, 1800]);
    /* The rest of the cut row is dragged as a row on any page is, and so is the
       row behind it. */
    const ratio = await page.evaluate(() => window.devicePixelRatio || 1);
    const height = async (r: number): Promise<number> => {
        const { top, bottom } = (await frames(page, 1))[0]!.rows[r]!;
        return bottom - top;
    };
    for (const r of [1, 2]) {
        const was = await height(r);
        await drag(page, await under(page, r, { n: 1 }), { y: 30 }, 1);
        expect(Math.abs((await height(r)) - was - 30 * ratio)).toBeLessThan(1.5);
    }
    expect((await saved(page)).heights).toHaveLength(2);
});

test('a table in a cell has its own lines', async ({ page }) => {
    const inner = table([900, 900], [row([cell(900, p('a')), cell(900, p('b'))])]);
    const rows = [row([cell(3000, `${inner}${p('')}`), cell(2400, p('right'))])];
    await open(page, `${p('before')}${table([3000, 2400], rows)}${p('after')}`);
    await drag(page, await behind(page, 0, { t: 1 }), { x: 16 });
    near((await saved(page)).columns, [3000, 2400, 1140, 660]);
    await drag(page, await behind(page, 0, { t: 0 }), { x: 40 });
    near((await saved(page)).columns, [3600, 1800, 1140, 660]);
});

test('a table in a footnote has its lines while the note is open', async ({ page }) => {
    await boot(page);
    await page.evaluate(async () => {
        const dispatch = (window as any).__dispatch;
        await dispatch({ type: 'INSERT_FOOTNOTE' });
        await dispatch({ type: 'INSERT_TABLE_AT_CARET', rows: 2, cols: 2 });
    });
    await settle(page);
    const width = async (): Promise<number> => {
        const first = (await frames(page))[0]!.rows[0]!.cells[0]!;
        return first.right - first.left;
    };
    const was = await width();
    await drag(page, await behind(page, 0), { x: 40 });
    expect(Math.abs((await width()) - was - 40)).toBeLessThan(1.5);
    await press(page, 'Control+z');
    expect(Math.abs((await width()) - was)).toBeLessThan(1);
});

/** Where a press picks column `c`, row `r`, or all: beside the table. */
async function above(page: Page, c: number, { n = 0 } = {}) {
    const [frame] = await frames(page, n);
    const at = frame!.rows[0]!.cells.find((x) => x.from === c)!;
    const place = await on(page, n, (at.left + at.right) / 2, frame!.rows[0]!.top);
    return { x: place.x, y: place.y - 3 };
}
async function beside(page: Page, r: number, { n = 0 } = {}) {
    const [frame] = await frames(page, n);
    const line = frame!.rows[r]!;
    const place = await on(page, n, frame!.rtl ? frame!.right : frame!.left, (line.top + line.bottom) / 2);
    return { x: place.x + (frame!.rtl ? 9 : -9), y: place.y };
}

const NINE = [0, 1, 2].map((r) => [0, 1, 2].map((c) => `r${r}c${c}`));
/** The nine cells, those `gone` says without their text. */
const without = (gone: (r: number, c: number) => boolean): string[][] =>
    NINE.map((cells, r) => cells.map((text, c) => (gone(r, c) ? '' : text)));

test('a column is picked above it, a row beside it, the whole table at its corner', async ({
    page,
}) => {
    await open(page, `${p('before')}${table(THREE, [three(0), three(1), three(2)])}${p('after')}`);
    const column = await above(page, 1);
    await pointerAt(page, column, 'pointer');
    await expect(page.locator('.table-bar')).toHaveCount(1);
    await page.mouse.click(column.x, column.y);
    await press(page, 'Delete');
    expect(await mirrorRows(page)).toEqual(without((_, c) => c === 1));
    await press(page, 'Control+z');

    /* Down the margin, and back up by one. */
    const [from, to, then] = [await beside(page, 0), await beside(page, 2), await beside(page, 1)];
    await pointerAt(page, from, 'pointer');
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 6 });
    await page.mouse.move(then.x, then.y, { steps: 3 });
    await page.mouse.up();
    await press(page, 'Delete');
    expect(await mirrorRows(page)).toEqual(without((r) => r < 2));
    await press(page, 'Control+z');

    /* The square at its corner: Backspace takes the table. */
    const handle = page.locator('.table-handle');
    await page.mouse.move(column.x, column.y + 20);
    await expect(handle).toHaveCount(1);
    const square = (await handle.boundingBox())!;
    await page.mouse.click(square.x + square.width / 2, square.y + square.height / 2);
    await press(page, 'Backspace');
    expect(await mirrorRows(page)).toEqual([]);
    await press(page, 'Control+z');
    expect(await mirrorRows(page)).toEqual(NINE);
    await page.mouse.move(column.x, column.y + 500);
    await expect(handle).toHaveCount(0);
});

test('in a right-to-left table the first column is the right one, and the rows are picked there', async ({
    page,
}) => {
    const rows = [three(0), three(1), three(2)];
    await open(page, `${p('before')}${table(THREE, rows, '<w:bidiVisual/>')}${p('after')}`);
    const [first, second] = [await above(page, 0), await above(page, 1)];
    expect(first.x).toBeGreaterThan(second.x);
    await pointerAt(page, first, 'pointer');
    await page.mouse.down();
    await page.mouse.move(second.x, second.y + 60, { steps: 5 });
    await page.mouse.up();
    await press(page, 'Delete');
    expect(await mirrorRows(page)).toEqual(without((_, c) => c < 2));
    await press(page, 'Control+z');
    const row = await beside(page, 1);
    expect(row.x).toBeGreaterThan(first.x);
    await pointerAt(page, row, 'pointer');
    await page.mouse.click(row.x, row.y);
    await press(page, 'Delete');
    expect(await mirrorRows(page)).toEqual(without((r) => r === 1));
});

test('rows are picked on over the next page', async ({ page }) => {
    const rows = Array.from({ length: 60 }, (_, r) => row(THREE.map((w) => cell(w, p(`${r}`)))));
    await open(page, `${table(THREE, rows)}${p('after')}`);
    /* The end of the first page and the start of the second. */
    await page.mouse.move(640, 700);
    await page.mouse.wheel(0, 300);
    await expect(page.locator('.editor-page[data-page-index="1"] canvas')).toHaveCount(1);
    await settle(page);
    const last = (await frames(page, 0))[0]!.rows.length - 1;
    const [from, to] = [await beside(page, last), await beside(page, 1, { n: 1 })];
    await pointerAt(page, from, 'pointer');
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 8 });
    await settle(page);
    await page.mouse.up();
    await press(page, 'Delete');
    const texts = (await mirrorRows(page)).map(([first]) => first);
    const gone = texts.flatMap((text, r) => (text === '' ? [r] : []));
    expect(gone).toEqual([last, last + 1, last + 2]);
});
