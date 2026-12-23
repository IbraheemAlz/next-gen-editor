import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Epic #733 — the Word-for-the-web oracle rows where Word for the web AND
 * Google Docs agree and ours differed, through the REAL shell: keys go to
 * the hidden textarea (`HiddenInput.onKeyDown` / `beforeinput`), a
 * double-click to the page canvas (`pointer.ts`).
 *
 *  - #738 (rows A1 / A2): End on a WRAPPED line stops before the space the
 *    line ends in, so a typed marker joins the line's last word on that
 *    line (`zetaQ eta`). Shift+End is kept (owner decision, row B4): it
 *    selects through that space, to the wrap point.
 *  - #739 (row A4): Ctrl+Up = the start of the paragraph, then of the
 *    previous one; Ctrl+Down = the start of the next paragraph; Shift
 *    extends paragraph-wise.
 *  - #743 (row B5): a double-click ends the word at a full stop (`123` of
 *    `123.45`, `b` of `a@b.com`, `example` of `www.example.org`), keeps the
 *    apostrophe of `don't` inside; Ctrl+Right stops at the same edges.
 *
 * `__dispatch` only opens the document, parks the caret (setup) and reads
 * state back; every action under test is a real key / click. Results are
 * read from the engine's own replies and the document text (headless
 * Chrome never composites the interactive canvas, CLAUDE.md). */

test.use({ viewport: { width: 1280, height: 900 } });

const INPUT = 'textarea[data-nge-hidden-input]';

interface Rect {
    x: number;
    y: number;
    w: number;
    h: number;
}

interface Pos {
    path: { steps: Array<{ kind: string; idx?: number }> };
    offset: number;
}

interface Sel {
    range: { start: Pos; end: Pos };
    caret: Rect;
}

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

/** Record every SELECTION_CHANGED the client fans out (setup). */
async function recordSelection(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        if (w.__oracleSelLog) return;
        w.__oracleSelLog = true;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__oracleSel = e;
        });
    });
}

/** The engine's selection after every command already posted. */
async function sel(page: Page): Promise<Sel> {
    await settle(page);
    return page.evaluate(() => (window as any).__oracleSel as Sel);
}

/** The block index + offset of the selection's caret end. */
const blockOf = (p: Pos): number => p.path.steps[0]?.idx ?? -1;

/** Replace the document with plain text (one paragraph per line). */
async function openText(page: Page, text: string): Promise<void> {
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'oracle.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await recordSelection(page);
    await settle(page);
}

/** Setup: a collapsed caret at `(block, offset)`; answers its rect
 *  (page-0 local device px). */
async function park(page: Page, block: number, offset: number): Promise<Rect> {
    const p = { path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset };
    const evt = await dispatch(page, { type: 'SET_SELECTION', range: { start: p, end: p }, caret: p });
    expect(evt.type).toBe('SELECTION_CHANGED');
    await page.locator(INPUT).focus();
    return evt.caret as Rect;
}

/** The body paragraphs' text from the accessibility mirror — read without
 *  touching the selection (unlike `documentText`, which selects all). */
async function paragraphs(page: Page): Promise<string[]> {
    await settle(page);
    return page.locator('.a11y-mirror > p').allTextContents();
}

const WRAPPED = Array.from(
    { length: 6 },
    () => 'alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu',
).join(' ');

test.beforeEach(async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
});

test('#738: End on a wrapped line stops before its trailing space; Shift+End (kept) selects through it', async ({
    page,
}) => {
    await openText(page, `${WRAPPED}\nnext`);
    /* Setup: where the first line wraps — the start of the second line
       (Down then Home from the paragraph start). */
    const line1 = await park(page, 0, 0);
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    const line2 = await sel(page);
    expect(line2.caret.y, 'precondition: the paragraph wraps').toBeGreaterThan(line1.y);
    const wrap = line2.range.end.offset;
    expect(WRAPPED[wrap - 1], 'precondition: the first line ends in a space').toBe(' ');

    /* End from inside the first line: before the trailing space, drawn on
       the first line. */
    await park(page, 0, 8);
    await page.keyboard.press('End');
    const end = await sel(page);
    expect(end.range.end.offset).toBe(wrap - 1);
    expect(end.range.start.offset).toBe(wrap - 1);
    expect(end.caret.y, 'End is drawn on the first line').toBeCloseTo(line1.y, 0);
    expect(end.caret.x).toBeGreaterThan(line1.x);

    /* A typed marker joins the first line's last word (`muQ alpha`), it
       does not glue onto the second line's first word. */
    await page.keyboard.type('Q');
    await expect
        .poll(async () => (await paragraphs(page))[0])
        .toBe(`${WRAPPED.slice(0, wrap - 1)}Q${WRAPPED.slice(wrap - 1)}`);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await paragraphs(page))[0]).toBe(WRAPPED);

    /* Shift+End (kept, owner decision): through the space to the wrap
       point, the caret still drawn at the end of the first line; Delete
       then removes the space too. */
    await park(page, 0, 8);
    await page.keyboard.press('Shift+End');
    const ext = await sel(page);
    expect([ext.range.start.offset, ext.range.end.offset]).toEqual([8, wrap]);
    expect(ext.caret.y).toBeCloseTo(line1.y, 0);
    await page.keyboard.press('Delete');
    await expect
        .poll(async () => (await paragraphs(page))[0])
        .toBe(`${WRAPPED.slice(0, 8)}${WRAPPED.slice(wrap)}`);
    await page.keyboard.press('Control+z');

    /* The paragraph's last line: End is the paragraph end. */
    await park(page, 1, 1);
    await page.keyboard.press('End');
    expect((await sel(page)).range.end.offset).toBe('next'.length);
});

test('#739: Ctrl+Up goes to the paragraph start, then the previous one; Ctrl+Down to the next paragraph start; Shift extends', async ({
    page,
}) => {
    const row = '0123456789abcdefghij';
    await openText(page, `${WRAPPED}\n${row}\nab\n${row}`);

    /* 1. Mid paragraph 2, Ctrl+Up, type Q: `Q0123…`. */
    await park(page, 1, 10);
    await page.keyboard.press('Control+ArrowUp');
    await page.keyboard.type('Q');
    await expect.poll(async () => (await paragraphs(page))[1]).toBe(`Q${row}`);
    /* 2. Undo (the caret returns to the paragraph start), Ctrl+Up again,
       type R: the previous paragraph's start. */
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await paragraphs(page))[1]).toBe(row);
    expect((await sel(page)).range.end).toMatchObject({ offset: 0 });
    await page.keyboard.press('Control+ArrowUp');
    await page.keyboard.type('R');
    await expect.poll(async () => (await paragraphs(page))[0]).toBe(`R${WRAPPED}`);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await paragraphs(page))[0]).toBe(WRAPPED);

    /* 3. Three characters into paragraph 1, Ctrl+Down, type S: the next
       paragraph's start — not one line down inside the wrapped one. */
    await park(page, 0, 3);
    await page.keyboard.press('Control+ArrowDown');
    await page.keyboard.type('S');
    await expect.poll(async () => (await paragraphs(page)).slice(0, 2)).toEqual([WRAPPED, `S${row}`]);
    await page.keyboard.press('Control+z');

    /* Ctrl+Down walks paragraph by paragraph; the last one ends at its end. */
    await park(page, 1, 4);
    const walk: Array<[number, number]> = [];
    for (let i = 0; i < 3; i++) {
        await page.keyboard.press('Control+ArrowDown');
        const s = await sel(page);
        walk.push([blockOf(s.range.end), s.range.end.offset]);
    }
    expect(walk).toEqual([
        [2, 0],
        [3, 0],
        [3, row.length],
    ]);

    /* Shift extends paragraph-wise: from mid paragraph 2, Ctrl+Shift+Down
       selects to the next paragraph's start (its mark included), so Delete
       joins the two. */
    await park(page, 1, 10);
    await page.keyboard.press('Control+Shift+ArrowDown');
    const ext = await sel(page);
    expect([blockOf(ext.range.start), ext.range.start.offset]).toEqual([1, 10]);
    expect([blockOf(ext.range.end), ext.range.end.offset]).toEqual([2, 0]);
    await page.keyboard.press('Delete');
    await expect.poll(async () => (await paragraphs(page)).slice(1, 3)).toEqual(['0123456789ab', row]);
    await page.keyboard.press('Control+z');
    /* Ctrl+Shift+Up: back to the paragraph start, the anchor kept. */
    await park(page, 1, 10);
    await page.keyboard.press('Control+Shift+ArrowUp');
    const up = await sel(page);
    expect([up.range.start.offset, up.range.end.offset]).toEqual([0, 10]);
    await page.keyboard.press('Delete');
    await expect.poll(async () => (await paragraphs(page))[1]).toBe('abcdefghij');
});

/** A page-0 local device-px point as viewport (mouse) coordinates. */
async function toClient(page: Page, p: { x: number; y: number }): Promise<{ x: number; y: number }> {
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await expect(canvas).toBeVisible();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page 0 canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    return { x: box.x + p.x / dpr, y: box.y + p.y / dpr };
}

/** Setup: the middle of the character `[a, a + 1)` of paragraph `block`
 *  (ASCII), as mouse coordinates. */
async function charAt(page: Page, block: number, a: number): Promise<{ x: number; y: number }> {
    const ra = await park(page, block, a);
    const rb = await park(page, block, a + 1);
    return toClient(page, { x: (ra.x + rb.x) / 2, y: ra.y + ra.h / 2 });
}

test('#743: a double-click ends the word at a full stop and keeps the apostrophe inside; Ctrl+Right stops there too', async ({
    page,
}) => {
    const P0 = '123.45 four-five don\'t';
    const P1 = 'a@b.com www.example.org';
    await openText(page, `${P0}\n${P1}`);
    const cases: Array<[number, string, number, string]> = [
        /* [block, the token, the char double-clicked inside it, result] */
        [0, '123.45', 1, `W.45 four-five don't`],
        [0, 'four-five', 1, `123.45 W-five don't`],
        [0, "don't", 2, '123.45 four-five W'],
        [1, 'b.com', 0, 'a@W.com www.example.org'],
        [1, 'example', 3, 'a@b.com www.W.org'],
    ];
    for (const [block, token, nth, expected] of cases) {
        const text = block === 0 ? P0 : P1;
        const p = await charAt(page, block, text.indexOf(token) + nth);
        await page.mouse.dblclick(p.x, p.y);
        await page.keyboard.type('W');
        await expect
            .poll(async () => (await paragraphs(page))[block], { message: `${token}[${nth}]` })
            .toBe(expected);
        await page.keyboard.press('Control+z');
        await expect.poll(async () => (await paragraphs(page))[block]).toBe(text);
    }

    /* Ctrl+Right walks the same words: `123` | `.` | `45 ` | `four`. */
    await park(page, 0, 0);
    const stops: number[] = [];
    for (let i = 0; i < 4; i++) {
        await page.keyboard.press('Control+ArrowRight');
        stops.push((await sel(page)).range.end.offset);
    }
    expect(stops).toEqual([3, 4, 7, 11]);
});
