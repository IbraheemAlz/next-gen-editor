import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { pickTableSize } from './helpers/tables';

/* Issue #757 (oracle row C9) — `Before`, a 3 x 3 table, `After`; the mouse
 * is dragged from the first cell to the last, so every cell is selected:
 *
 *  - Backspace deletes the TABLE (Word for the web and Google Docs), the
 *    caret at the start of `After`; ours used to clear the cells;
 *  - Delete clears every cell and keeps the table;
 *  - Cut (the copy, then the Backspace the shell sends, #650) removes it;
 *  - typing over the selection keeps the table and fills the first cell;
 *  - a whole ROW is cleared by both keys (row C8: Google Docs does what we
 *    do, so we keep it);
 *  - in review mode Backspace marks every row deleted: accepting removes the
 *    table, rejecting keeps it.
 *
 * Every gesture under test is a real pointer drag on the page canvas, a key
 * on the hidden textarea or a toolbar click. `__dispatch` only reads caret
 * rects for the drag's ends (setup, before the gesture). The document is
 * read from the accessibility mirror (valid under headless Chrome). */

test.use({ viewport: { width: 1280, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';
const LABEL = (r: number, c: number): string => `${'abc'[r]}${c + 1}`;
const ORIGINAL = [0, 1, 2].map((r) => [0, 1, 2].map((c) => LABEL(r, c)));
const EMPTY = [0, 1, 2].map(() => ['', '', '']);

interface Point {
    x: number;
    y: number;
}

/** The body as the mirror shows it: `Before`, the table's rows, `After`. */
async function body(page: Page): Promise<(string | string[][])[]> {
    await settle(page);
    return page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror');
        if (!root) throw new Error('no a11y mirror');
        return [...root.querySelectorAll(':scope > p, :scope > table')].map((el) =>
            el instanceof HTMLTableElement
                ? [...el.rows].map((tr) => [...tr.cells].map((td) => td.textContent ?? ''))
                : (el.textContent ?? ''),
        );
    });
}

/** Boot and build the document through the UI; the centre of each cell. */
async function oracleDoc(page: Page): Promise<Point[][]> {
    await boot(page);
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Before');
    await pickTableSize(page);
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(9);
    await input.focus();
    for (const label of ORIGINAL.flat()) {
        await page.keyboard.type(label);
        if (label !== 'c3') await page.keyboard.press('Tab');
    }
    await page.keyboard.press('Control+End');
    await page.keyboard.type('After');
    expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);

    const rects = await page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        const caretAt = async (steps: unknown[], offset: number) => {
            const p = { path: { steps }, offset };
            const e = await d({ type: 'SET_SELECTION', range: { start: p, end: p }, caret: p });
            if (e.type !== 'SELECTION_CHANGED') throw new Error(e.type);
            return e.caret as { x: number; y: number; w: number; h: number };
        };
        const out = [];
        for (let row = 0; row < 3; row++) {
            const line = [];
            for (let col = 0; col < 3; col++) {
                line.push(
                    await caretAt(
                        [
                            { kind: 'BLOCK', idx: 1 },
                            { kind: 'CELL', row, col },
                            { kind: 'BLOCK', idx: 0 },
                        ],
                        1,
                    ),
                );
            }
            out.push(line);
        }
        await caretAt([{ kind: 'BLOCK', idx: 2 }], 5);
        return out;
    });
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return rects.map((line) =>
        line.map((r) => ({ x: box.x + r.x / dpr, y: box.y + (r.y + r.h / 2) / dpr })),
    );
}

/** Drag the mouse from `from` to `to`. */
async function drag(page: Page, from: Point, to: Point, cells: number): Promise<void> {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move((from.x + to.x) / 2, (from.y + to.y) / 2, { steps: 4 });
    await page.mouse.move(to.x, to.y, { steps: 4 });
    await page.mouse.up();
    await settle(page);
    await expect(page.locator('.selection-rect')).toHaveCount(cells);
}

test('Backspace over a table selected whole deletes it, Delete clears it, Ctrl+Z restores it', async ({
    page,
}) => {
    test.setTimeout(120_000);
    const at = await oracleDoc(page);

    await drag(page, at[0]![0]!, at[2]![2]!, 9);
    await page.keyboard.press('Backspace');
    expect(await body(page)).toEqual(['Before', 'After']);
    /* The caret is at the start of `After`. */
    await page.keyboard.type('>');
    expect(await body(page)).toEqual(['Before', '>After']);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);

    /* Dragged backwards, from the last cell to the first: the same. */
    await drag(page, at[2]![2]!, at[0]![0]!, 9);
    await page.keyboard.press('Backspace');
    expect(await body(page)).toEqual(['Before', 'After']);
    await page.keyboard.press('Control+z');
    expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);

    await drag(page, at[0]![0]!, at[2]![2]!, 9);
    await page.keyboard.press('Delete');
    expect(await body(page)).toEqual(['Before', EMPTY, 'After']);
    await page.keyboard.press('Control+z');
    expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);
});

test('a whole row is cleared by both keys, and typing over the table keeps it', async ({ page }) => {
    test.setTimeout(120_000);
    const at = await oracleDoc(page);
    for (const key of ['Backspace', 'Delete']) {
        await drag(page, at[0]![0]!, at[0]![2]!, 3);
        await page.keyboard.press(key);
        expect(await body(page), key).toEqual([
            'Before',
            [EMPTY[0], ORIGINAL[1], ORIGINAL[2]],
            'After',
        ]);
        await page.keyboard.press('Control+z');
        expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);
    }
    await drag(page, at[0]![0]!, at[2]![2]!, 9);
    await page.keyboard.type('Z');
    expect(await body(page)).toEqual(['Before', [['Z', '', ''], EMPTY[1], EMPTY[2]], 'After']);
});

test('Cut over a table selected whole copies its cells and removes it', async ({ page, context }) => {
    test.setTimeout(120_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const at = await oracleDoc(page);
    await page.evaluate(() => navigator.clipboard.writeText('before'));
    await drag(page, at[0]![0]!, at[2]![2]!, 9);
    await page.keyboard.press('Control+x');
    await expect
        .poll(() => page.evaluate(() => navigator.clipboard.readText().catch(() => '')), {
            timeout: 10_000,
        })
        .toBe(ORIGINAL.map((r) => r.join('\t')).join('\n'));
    await expect.poll(() => body(page)).toEqual(['Before', 'After']);
    await page.keyboard.press('Control+z');
    expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);
});

test('review mode marks the table deleted: reject keeps it, accept removes it', async ({ page }) => {
    test.setTimeout(120_000);
    const at = await oracleDoc(page);
    const track = page.getByRole('button', { name: 'Track changes', exact: true });
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    for (const [resolve, left] of [
        ['Reject all revisions', ['Before', ORIGINAL, 'After']],
        ['Accept all revisions', ['Before', 'After']],
    ] as const) {
        await drag(page, at[0]![0]!, at[2]![2]!, 9);
        await page.keyboard.press('Backspace');
        /* Struck, not removed. */
        expect(await body(page)).toEqual(['Before', ORIGINAL, 'After']);
        await page.getByRole('button', { name: resolve }).click();
        expect(await body(page), resolve).toEqual(left);
    }
});
