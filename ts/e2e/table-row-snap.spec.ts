import { test, expect, type Page } from '@playwright/test';
import { bandBox, pageCard } from './helpers/bands';
import { boot, settle } from './helpers/editor';

/* Issue #615 — the Word for the web oracle (2026-12-23), through the REAL
 * UI: a paragraph `Before`, then a 3 x 3 table whose rows read
 * `a1 a2 a3 / b1 b2 b3 / c1 c2 c3`. A click at the start of `Before`, a
 * Shift+click inside `b2`:
 *
 *  - the selection SNAPS to whole rows: rows 1 and 2 entirely (`a3` and
 *    `b3` included), not a range ending inside `b2` — the engine's own
 *    selection (`SELECTION_CHANGED.range`), the overlay and the clipboard;
 *  - Delete removes `Before` with its mark and CLEARS rows 1-2, which stay
 *    (row 3 untouched), the caret in `a1`;
 *  - Backspace removes `Before` AND rows 1-2 — only row 3 is left;
 *  - Cut (Ctrl+X: the copy, then the Backspace the shell sends) does what
 *    Backspace does and puts the snapped rows on the clipboard;
 *  - issue #756 (2026-12-24): typing, a paste and Enter over it CLEAR rows
 *    1-2 like Delete, and the text goes where the range starts — the first
 *    cell when `Before` went, behind `Bef` when the range starts inside it;
 *    Delete in an EMPTY paragraph above the table removes it and puts the
 *    caret at the end of the paragraph above.
 *
 * Every action under test is a real pointer event on the page canvas
 * (`pointer.ts`: the Shift+click is `EXTEND_SELECTION_TO_POINT`) or a key
 * on the hidden textarea. `__dispatch` only reads caret rects for the click
 * targets (setup, before the gesture) and the selection's text
 * (`GET_SELECTION_AS_CLIPBOARD`, which does not move it). The cell
 * structure is the accessibility mirror (`.a11y-mirror`), valid under
 * headless Chrome (CLAUDE.md: the canvas is not composited there). */

test.use({ viewport: { width: 1280, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';
const LABEL = (r: number, c: number): string => `${'abc'[r]}${c + 1}`;

type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };
interface Pos {
    path: { steps: Step[] };
    offset: number;
}
interface Rect {
    x: number;
    y: number;
    w: number;
    h: number;
}

const BEFORE_START: Pos = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
const IN_B2: Pos = {
    path: {
        steps: [
            { kind: 'BLOCK', idx: 1 },
            { kind: 'CELL', row: 1, col: 1 },
            { kind: 'BLOCK', idx: 0 },
        ],
    },
    offset: 1,
};

/** Compact `B1/C0,1/B0@2` rendering of a position. */
function at(p: Pos): string {
    const steps = p.path.steps
        .map((s) => (s.kind === 'BLOCK' ? `B${s.idx}` : `C${s.row},${s.col}`))
        .join('/');
    return `${steps}@${p.offset}`;
}

/** The engine's last `SELECTION_CHANGED`, after every command posted. */
async function selection(page: Page): Promise<{ start: string; end: string; rects: number }> {
    await settle(page);
    return page.evaluate(() => {
        const e = (window as any).__lastSel;
        if (!e) throw new Error('no SELECTION_CHANGED observed');
        return { start: e.range.start, end: e.range.end, rects: e.rects.length };
    }).then((s: any) => ({ start: at(s.start), end: at(s.end), rects: s.rects }));
}

/** The selected text, read without moving the selection. */
async function selectedText(page: Page): Promise<string> {
    await settle(page);
    return page.evaluate(async () => {
        const clip = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return clip.type === 'CLIPBOARD_PAYLOAD' ? (clip.plain as string) : `<${clip.type}>`;
    });
}

/** The body paragraphs and the top-level table's cells (`"r,c": text`). */
async function mirror(page: Page): Promise<{ body: string[]; cells: Record<string, string> }> {
    await settle(page);
    return page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror');
        if (!root) throw new Error('no a11y mirror');
        const body = [...root.querySelectorAll(':scope > p')].map((p) => p.textContent ?? '');
        const cells: Record<string, string> = {};
        for (const td of root.querySelectorAll<HTMLElement>(':scope > table > tbody > tr > td')) {
            cells[`${td.dataset.row},${td.dataset.col}`] = [...td.querySelectorAll(':scope > p')]
                .map((p) => p.textContent ?? '')
                .join('\n');
        }
        return { body, cells };
    });
}

/** The cells as rows of texts, row-major. */
function rows(cells: Record<string, string>): string[][] {
    const out: string[][] = [];
    for (const [key, text] of Object.entries(cells)) {
        const [r, c] = key.split(',').map(Number) as [number, number];
        (out[r] ??= [])[c] = text;
    }
    return out;
}

const ORIGINAL = [
    ['a1', 'a2', 'a3'],
    ['b1', 'b2', 'b3'],
    ['c1', 'c2', 'c3'],
];

/** Boot, type `Before`, insert the toolbar's 3 x 3 table after it, fill its
 *  cells (Tab between them) and type `After` into the paragraph after it. */
async function oracleDoc(page: Page): Promise<void> {
    await boot(page);
    await page.evaluate(() => {
        const w = window as any;
        w.__lastSel = undefined;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__lastSel = e;
        });
    });
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Before');
    await page.getByRole('button', { name: 'Insert 3×3 table' }).click();
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(9);
    await input.focus();
    for (let r = 0; r < 3; r++) {
        for (let c = 0; c < 3; c++) {
            await page.keyboard.type(LABEL(r, c));
            if (r < 2 || c < 2) await page.keyboard.press('Tab');
        }
    }
    await page.keyboard.press('Control+End');
    await page.keyboard.type('After');
    const m = await mirror(page);
    expect(m.body).toEqual(['Before', 'After']);
    expect(rows(m.cells)).toEqual(ORIGINAL);
}

/** Viewport points for the two gestures, from the engine's caret rects
 *  (setup: read BEFORE the gesture, the caret then parked at the end so
 *  only the clicks can move it). */
async function targets(page: Page): Promise<{ before: { x: number; y: number }; b2: { x: number; y: number } }> {
    const rects = await page.evaluate(
        async ({ a, b }) => {
            const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
            const rectOf = async (p: unknown): Promise<Rect> => {
                const e = await d({ type: 'SET_SELECTION', range: { start: p, end: p }, caret: p });
                if (e.type !== 'SELECTION_CHANGED') throw new Error(e.type);
                return e.caret as Rect;
            };
            const ra = await rectOf(a);
            const rb = await rectOf(b);
            const end = { path: { steps: [{ kind: 'BLOCK', idx: 2 }] }, offset: 5 };
            await d({ type: 'SET_SELECTION', range: { start: end, end }, caret: end });
            return { ra, rb };
        },
        { a: BEFORE_START, b: IN_B2 },
    );
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const point = (r: Rect) => ({ x: box.x + (r.x + 1) / dpr, y: box.y + (r.y + r.h / 2) / dpr });
    return { before: point(rects.ra), b2: point(rects.rb) };
}

/** Click at the start of `Before`, Shift+click inside `b2`. */
async function selectIntoB2(page: Page, p: { before: { x: number; y: number }; b2: { x: number; y: number } }): Promise<void> {
    await page.mouse.click(p.before.x, p.before.y);
    expect((await selection(page)).end).toBe('B0@0');
    await page.keyboard.down('Shift');
    await page.mouse.click(p.b2.x, p.b2.y);
    await page.keyboard.up('Shift');
    const sel = await selection(page);
    /* Snapped: from the start of `Before` to the END OF ROW 2 (after b3). */
    expect([sel.start, sel.end]).toEqual(['B0@0', 'B1/C1,2/B0@2']);
    expect(await selectedText(page)).toBe('Before\na1\ta2\ta3\nb1\tb2\tb3');
}

test('a Shift+click from body text into a cell selects whole rows; Delete clears them, Backspace removes them', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await oracleDoc(page);
    const p = await targets(page);

    await selectIntoB2(page, p);
    /* The overlay paints `Before` and every cell of rows 1-2 (a3 and b3
       included): seven rects, the engine's own list. */
    const sel = await selection(page);
    expect(sel.rects).toBe(7);
    await expect(page.locator('.selection-rect')).toHaveCount(7);

    /* Delete: `Before` goes with its mark, rows 1-2 are cleared and kept,
       row 3 untouched; the caret in a1. */
    await page.keyboard.press('Delete');
    let m = await mirror(page);
    expect(m.body).toEqual(['After']);
    expect(rows(m.cells)).toEqual([
        ['', '', ''],
        ['', '', ''],
        ['c1', 'c2', 'c3'],
    ]);
    const caret = await selection(page);
    expect([caret.start, caret.end]).toEqual(['B0/C0,0/B0@0', 'B0/C0,0/B0@0']);
    /* One undo step brings everything back. */
    await page.keyboard.press('Control+z');
    m = await mirror(page);
    expect(m.body).toEqual(['Before', 'After']);
    expect(rows(m.cells)).toEqual(ORIGINAL);

    /* Backspace: `Before` and rows 1-2 go; only row 3 is left. */
    await selectIntoB2(page, p);
    await page.keyboard.press('Backspace');
    m = await mirror(page);
    expect(m.body).toEqual(['After']);
    expect(rows(m.cells)).toEqual([['c1', 'c2', 'c3']]);
    await page.keyboard.press('Control+z');
    m = await mirror(page);
    expect(m.body).toEqual(['Before', 'After']);
    expect(rows(m.cells)).toEqual(ORIGINAL);
});

test('Cut over a selection snapped to whole rows copies them and removes them', async ({ page, context }) => {
    test.setTimeout(120_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await oracleDoc(page);
    const p = await targets(page);
    await page.evaluate(() => navigator.clipboard.writeText('before'));
    await selectIntoB2(page, p);
    await page.keyboard.press('Control+x');
    await expect
        .poll(
            () =>
                page.evaluate(async () => {
                    /* A read racing the shell's write throws: poll again. */
                    try {
                        for (const item of await navigator.clipboard.read()) {
                            if (item.types.includes('text/plain')) {
                                return (await item.getType('text/plain')).text();
                            }
                        }
                    } catch {
                        /* fall through */
                    }
                    return '';
                }),
            { timeout: 10_000 },
        )
        .toBe('Before\na1\ta2\ta3\nb1\tb2\tb3');
    await expect.poll(async () => (await mirror(page)).body).toEqual(['After']);
    expect(rows((await mirror(page)).cells)).toEqual([['c1', 'c2', 'c3']]);
});

const CLEARED = [
    ['', '', ''],
    ['', '', ''],
    ['c1', 'c2', 'c3'],
];

/** `CLEARED` with `text` in its first cell. */
const clearedWith = (text: string): string[][] => [[text, '', ''], ...CLEARED.slice(1)];

test('typing, a paste and Enter over the snapped rows clear them and keep them (#756)', async ({
    page,
    context,
}) => {
    test.setTimeout(120_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await oracleDoc(page);
    const p = await targets(page);
    const expectDoc = async (body: string[], cells: string[][]): Promise<void> => {
        await expect
            .poll(async () => {
                const m = await mirror(page);
                return { body: m.body, cells: rows(m.cells) };
            })
            .toEqual({ body, cells });
    };
    /* One Ctrl+Z brings back the text, the rows and the selection. */
    const undo = async (start: string): Promise<void> => {
        await page.keyboard.press('Control+z');
        await expectDoc(['Before', 'After'], ORIGINAL);
        const sel = await selection(page);
        expect([sel.start, sel.end]).toEqual([start, 'B1/C1,2/B0@2']);
    };

    /* From the start of `Before`: the paragraph goes, `X` in the first cell. */
    await selectIntoB2(page, p);
    await page.keyboard.type('X');
    await expectDoc(['After'], clearedWith('X'));
    expect((await selection(page)).end).toBe('B0/C0,0/B0@1');
    await undo('B0@0');

    await page.evaluate(() => navigator.clipboard.writeText('pasted'));
    await selectIntoB2(page, p);
    await page.keyboard.press('Control+v');
    await expectDoc(['After'], clearedWith('pasted'));
    await undo('B0@0');

    /* From inside it: `Bef` stays and the text follows it. */
    const fromTheMiddle = async (): Promise<void> => {
        await page.mouse.click(p.before.x, p.before.y);
        for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
        await page.keyboard.down('Shift');
        await page.mouse.click(p.b2.x, p.b2.y);
        await page.keyboard.up('Shift');
        const sel = await selection(page);
        expect([sel.start, sel.end]).toEqual(['B0@3', 'B1/C1,2/B0@2']);
    };
    await fromTheMiddle();
    await page.keyboard.type('X');
    await expectDoc(['BefX', 'After'], CLEARED);
    await undo('B0@3');
    await fromTheMiddle();
    await page.keyboard.press('Enter');
    await expectDoc(['Bef', '', 'After'], CLEARED);
    expect((await selection(page)).end).toBe('B1@0');
    await undo('B0@3');
});

test('Delete in an empty paragraph above a table goes to the end of the paragraph above (#756)', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await oracleDoc(page);
    const p = await targets(page);
    const texts = async (): Promise<string[]> => (await mirror(page)).body;
    const emptyLine = async (): Promise<void> => {
        await page.mouse.click(p.before.x, p.before.y);
        await page.keyboard.press('End');
        await page.keyboard.press('Enter');
        await expect.poll(texts).toEqual(['Before', '', 'After']);
        expect((await selection(page)).end).toBe('B1@0');
    };
    await emptyLine();
    await page.keyboard.press('Delete');
    await expect.poll(texts).toEqual(['Before', 'After']);
    expect((await selection(page)).end).toBe('B0@6');
    await page.keyboard.type('Q');
    await expect.poll(texts).toEqual(['BeforeQ', 'After']);
    expect(rows((await mirror(page)).cells)).toEqual(ORIGINAL);
    await page.keyboard.press('Backspace');

    /* Review mode: the line is struck, not removed, until it is accepted. */
    await emptyLine();
    const track = page.getByRole('button', { name: 'Track changes', exact: true });
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Delete');
    await expect.poll(async () => (await selection(page)).end).toBe('B0@6');
    expect(await texts()).toEqual(['Before', '', 'After']);
    await page.getByRole('button', { name: 'Accept all revisions' }).click();
    await expect.poll(texts).toEqual(['Before', 'After']);
    expect(rows((await mirror(page)).cells)).toEqual(ORIGINAL);
});

test('the same over a table in a header, with and without review mode (#756)', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
    await bandBox(page, 0, false);
    await page.keyboard.type('Head');
    await page.getByRole('button', { name: 'Insert 3×3 table' }).click();
    const banner = page.locator('.a11y-mirror [role="banner"]').first();
    await expect(banner.locator('td')).toHaveCount(9);
    await page.locator(INPUT).focus();
    for (const label of ['a1', 'a2', 'a3', 'b1']) {
        await page.keyboard.type(label);
        await page.keyboard.press('Tab');
    }
    const shown = async (): Promise<string[]> => {
        await settle(page);
        return banner.evaluate((el) => [...el.querySelectorAll('p')].map((q) => q.textContent ?? ''));
    };
    const before = await shown();
    expect(before.slice(0, 5)).toEqual(['Head', 'a1', 'a2', 'a3', 'b1']);

    /* Shift+Down from the start of `Head` takes row 1 whole. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Shift+ArrowDown');
    await page.keyboard.type('X');
    await expect.poll(async () => (await shown()).slice(0, 4)).toEqual(['X', '', '', 'b1']);
    await expect(banner.locator('td')).toHaveCount(9);
    await page.keyboard.press('Control+z');
    await expect.poll(shown).toEqual(before);

    /* Review mode strikes the cells' text; once accepted the row is empty. */
    const track = page.getByRole('button', { name: 'Track changes', exact: true });
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    await page.locator(INPUT).focus();
    await page.keyboard.type('X');
    await expect.poll(async () => (await shown()).slice(0, 5)).toEqual(['XHead', 'a1', 'a2', 'a3', 'b1']);
    await page.getByRole('button', { name: 'Accept all revisions' }).click();
    await expect.poll(async () => (await shown()).slice(0, 5)).toEqual(['X', '', '', '', 'b1']);
    await expect(banner.locator('td')).toHaveCount(9);
});
