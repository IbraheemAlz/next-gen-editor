import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { decideAll, reviewRows, setTracking } from './helpers/review';

/* Issue #618 — with Track Changes on, Delete (or Backspace) over a cell
 * rectangle marked every row the rectangle touched deleted, the cells beside
 * it included, and Accept All then removed those rows. Only the selected
 * cells' text is a change now; the cells and rows stay.
 *
 * Real UI: the rectangle is dragged with the mouse on the page canvas, the
 * keys go through the hidden textarea, the toggle and Accept / Reject all
 * are the toolbar's, the changes are read off the review pane and the table
 * off the accessibility mirror. `__dispatch` seeds the table and reads the
 * drag's end points. */

test.use({ viewport: { width: 1280, height: 1400 } });

const cell = (row: number, col: number, offset: number) => ({
    path: {
        steps: [
            { kind: 'BLOCK', idx: 1 },
            { kind: 'CELL', row, col },
            { kind: 'BLOCK', idx: 0 },
        ],
    },
    offset,
});

/** `intro`, then a 3 x 3 table reading `a1 b1 c1 / a2 b2 c2 / a3 b3 c3`. */
async function seed(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        await d({ type: 'INSERT_TEXT', at: undefined, text: 'intro' });
        await d({ type: 'INSERT_TABLE', at: { steps: [{ kind: 'BLOCK', idx: 1 }] }, rows: 3, cols: 3 });
        for (let row = 0; row < 3; row++) {
            for (let col = 0; col < 3; col++) {
                await d({ type: 'INSERT_TEXT', at: undefined, text: `${'abc'[col]}${row + 1}` });
                if (row < 2 || col < 2) {
                    await d({ type: 'MOVE_CARET', direction: 'NextCell', extend: false });
                }
            }
        }
    });
}

/** Client coordinates of the caret at `pos` (reads the engine's rect). */
async function pointAt(page: Page, pos: unknown): Promise<{ x: number; y: number }> {
    const caret = await page.evaluate(async (at) => {
        const r = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: at, end: at },
            caret: at,
        });
        return r.caret as { x: number; y: number; w: number; h: number };
    }, pos);
    const box = await page.locator('.editor-page[data-page-index="0"] canvas').first().boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return { x: box.x + caret.x / dpr, y: box.y + (caret.y + caret.h / 2) / dpr };
}

/** Drag from inside one cell to inside another. */
async function drag(page: Page, from: unknown, to: unknown): Promise<void> {
    const a = await pointAt(page, from);
    const b = await pointAt(page, to);
    await page.mouse.move(a.x, a.y);
    await page.mouse.down();
    await page.mouse.move((a.x + b.x) / 2, (a.y + b.y) / 2, { steps: 4 });
    await page.mouse.move(b.x, b.y, { steps: 4 });
    await page.mouse.up();
    await settle(page);
}

/** The mirror's table, one string per row. */
async function table(page: Page): Promise<string[]> {
    await settle(page);
    return page.evaluate(() =>
        Array.from(document.querySelectorAll('.a11y-mirror > table tr')).map((tr) =>
            Array.from(tr.querySelectorAll('td, th'))
                .map((td) => (td.textContent ?? '').trim())
                .join(' '),
        ),
    );
}

const FULL = ['a1 b1 c1', 'a2 b2 c2', 'a3 b3 c3'];

for (const key of ['Delete', 'Backspace']) {
    test(`${key} over a dragged rectangle marks only its cells' text (#618)`, async ({ page }) => {
        await boot(page);
        await seed(page);
        expect(await table(page)).toEqual(FULL);
        await setTracking(page, true);
        await drag(page, cell(0, 1, 0), cell(1, 2, 1));
        await page.keyboard.press(key);

        const rows = reviewRows(page);
        await expect(rows).toHaveCount(4);
        await expect(rows.locator('.nge-tc__kind')).toHaveText(Array(4).fill('Deleted'));
        expect(await table(page)).toEqual(FULL);

        await decideAll(page, 'Accept');
        expect(await table(page)).toEqual(['a1  ', 'a2  ', 'a3 b3 c3']);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+z');
        await expect(rows).toHaveCount(4);
        await decideAll(page, 'Reject');
        expect(await table(page)).toEqual(FULL);
    });
}

test('typing over a dragged rectangle fills its first cell and strikes the rest (#618)', async ({
    page,
}) => {
    await boot(page);
    await seed(page);
    await setTracking(page, true);
    /* Dragged from the top right to the bottom left. */
    await drag(page, cell(0, 2, 1), cell(1, 1, 1));
    await page.keyboard.type('Z');
    expect(await table(page)).toEqual(['a1 Zb1 c1', 'a2 b2 c2', 'a3 b3 c3']);
    await decideAll(page, 'Accept');
    expect(await table(page)).toEqual(['a1 Z ', 'a2  ', 'a3 b3 c3']);
});
