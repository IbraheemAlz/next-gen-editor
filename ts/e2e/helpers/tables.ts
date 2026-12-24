/* Helpers of the real-UI table layout specs (issues #607 / #623 / #637):
 * open a hand-written `.docx` through the File menu, click a cell on the
 * page canvas, read the selection overlay's line boxes. */
import { expect, type Page } from '@playwright/test';
import { openTab, type RibbonTab, settle } from './editor';
import { openFile } from './files';

export type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };

export interface Rect {
    x: number;
    y: number;
    w: number;
    h: number;
}

export const DOCX_MIME =
    'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

export const p = (text: string, ppr = ''): string =>
    `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}<w:r><w:t xml:space="preserve">${text}</w:t></w:r></w:p>`;

/** A `<w:tbl>` of `rows` (each a list of `<w:tc>` contents, or a
 *  `[tcPr, content]` pair) over the grid `grid` (twips). */
export function tbl(grid: number[], rows: Array<Array<string | [string, string]>>): string {
    const tc = (c: string | [string, string]): string =>
        typeof c === 'string'
            ? `<w:tc>${c}</w:tc>`
            : `<w:tc><w:tcPr>${c[0]}</w:tcPr>${c[1]}</w:tc>`;
    return (
        `<w:tbl><w:tblGrid>${grid.map((w) => `<w:gridCol w:w="${w}"/>`).join('')}</w:tblGrid>` +
        rows.map((r) => `<w:tr>${r.map(tc).join('')}</w:tr>`).join('') +
        '</w:tbl>'
    );
}

/** The path of cell `(row, col)`'s block `block` in the table at `table`. */
export const inCell = (table: Step[], row: number, col: number, block = 0): Step[] => [
    ...table,
    { kind: 'CELL', row, col },
    { kind: 'BLOCK', idx: block },
];

export const block = (idx: number): Step[] => [{ kind: 'BLOCK', idx }];

/** Open `docx` through the File menu's file input. */
export async function openDocx(page: Page, name: string, docx: Uint8Array): Promise<void> {
    await openFile(page, { name, mimeType: DOCX_MIME, buffer: Buffer.from(docx) });
}

/** Page-0 device-px caret rects at `places` (setup read-back: it moves the
 *  selection, nothing else). All of them in one page call: a paragraph read
 *  offset by offset waits for the page once per offset, and a test of 360 such
 *  reads ran into its 30 s on a busy machine (issue #963). */
export async function caretRectsAt(
    page: Page,
    places: Array<{ steps: Step[]; offset?: number }>,
): Promise<Rect[]> {
    return page.evaluate(
        (places) =>
            Promise.all(
                places.map(async ({ steps, offset = 0 }) => {
                    const at = { path: { steps }, offset };
                    const sel = await (window as any).__dispatch({
                        type: 'SET_SELECTION',
                        range: { start: at, end: at },
                        caret: at,
                    });
                    if (sel.type !== 'SELECTION_CHANGED') throw new Error(sel.type);
                    return sel.caret as Rect;
                }),
            ),
        places,
    );
}

/** The caret rect at one place. */
export async function caretRectAt(page: Page, steps: Step[], offset = 0): Promise<Rect> {
    const [rect] = await caretRectsAt(page, [{ steps, offset }]);
    return rect!;
}

/** Client coordinates of the page-0 device-px point `(x, y)`. */
export async function client(page: Page, x: number, y: number): Promise<{ x: number; y: number }> {
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    const b = await canvas.boundingBox();
    if (!b) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return { x: b.x + x / dpr, y: b.y + y / dpr };
}

/** A real mouse drag between two page-0 device-px points. */
export async function drag(
    page: Page,
    from: { x: number; y: number },
    to: { x: number; y: number },
): Promise<void> {
    const a = await client(page, from.x, from.y);
    const b = await client(page, to.x, to.y);
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move((a.x + b.x) / 2, (a.y + b.y) / 2, { steps: 4 });
    await page.mouse.move(b.x, b.y, { steps: 4 });
    await page.mouse.up();
    await settle(page);
}

/** The selection overlay's `n` boxes on page 0 (client CSS px), top to
 *  bottom, then left to right. Each is one laid-out line's box; inside a
 *  cell selection it is as wide as its cell. */
export async function selectionBoxes(page: Page, n: number): Promise<Rect[]> {
    const rects = page.locator('.editor-page[data-page-index="0"] .selection-rect');
    await expect(rects).toHaveCount(n);
    return rects.evaluateAll((els) =>
        els
            .map((el) => el.getBoundingClientRect())
            .map((r) => ({ x: r.left, y: r.top, w: r.width, h: r.height }))
            .sort((a, b) => a.y - b.y || a.x - b.x),
    );
}

/** Insert > Table at the caret: the square `cols` x `rows` of its grid. The
 *  tab that was open is open again afterwards. */
export async function pickTableSize(page: Page, cols = 3, rows = 3): Promise<void> {
    const before = (await page
        .locator('.nge-ribbon [role="tab"][aria-selected="true"]')
        .textContent()) as RibbonTab;
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: 'Insert table' }).click();
    await page.getByRole('menuitem', { name: `${cols} × ${rows} table`, exact: true }).click();
    await openTab(page, before);
}

/** The table context menu, for the cell the caret is in. */
export async function openTableMenu(page: Page): Promise<void> {
    await page.evaluate(() => {
        document.body.dispatchEvent(
            new MouseEvent('contextmenu', { clientX: 200, clientY: 200, bubbles: true, cancelable: true }),
        );
    });
}
