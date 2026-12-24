import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { savedMarkers } from './helpers/lists';

/* List editing through the REAL shell — Word for the web is the reference
 * (oracle epic #733, `.agent-scratch/oracle/RESULTS.md`):
 *
 * - Issue #752 (C4 / C5, Word and Google Docs agree) — Backspace at the
 *   start of a list item first removes the bullet (the text keeps its
 *   indent), then the indent, and only then joins the item to the one
 *   before. It used to join on the first press.
 * - Issue #768 (E2 / E3 / M2 / M3) — Tab inside an item's text, or after a
 *   Shift+Enter line break in it, inserts a TAB character; Tab at the
 *   start of a list's FIRST item moves the whole list; Tab at an item's
 *   start inside a table cell demotes it instead of moving to the next
 *   cell.
 * - Issue #769 (E7 race) — Enter / Tab / text / Shift+Tab typed at
 *   automation speed land on the item the caret is in: ONE synchronous
 *   `burst` (CLAUDE.md #310).
 * - Issue #744 — the toolbar's "Numbering options" menu: Continue
 *   numbering / Restart at 1.
 * - Issue #778 (J6) — a numbered RTL paragraph is indented from the RIGHT
 *   margin with its marker in the right-hand gutter (the marker used to be
 *   painted over the text, the indent applied on the left).
 *
 * `__dispatch` is used for setup (open, caret placement) and read-back
 * only; every behaviour under test goes through keys, pointer events on
 * the page canvas or toolbar clicks. */

test.use({ viewport: { width: 1280, height: 900 } });

const INPUT = 'textarea[data-nge-hidden-input]';

type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };
interface Rect {
    x: number;
    y: number;
    w: number;
    h: number;
}

const top = (idx: number): Step[] => [{ kind: 'BLOCK', idx }];

async function dispatch(page: Page, cmd: unknown): Promise<any> {
    return page.evaluate((c) => (window as any).__dispatch(c), cmd);
}

/** Setup: replace the document with plain text (one paragraph a line). */
async function openText(page: Page, text: string): Promise<void> {
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'lists.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

/** Setup / read-back: put the caret at `(steps, offset)`; returns the
 *  engine's SELECTION_CHANGED (caret rect in page-0 local device px,
 *  `list_ilvl`, `paragraph_indent` in pt). */
async function park(page: Page, steps: Step[], offset: number): Promise<any> {
    const at = { path: { steps }, offset };
    const evt = await dispatch(page, {
        type: 'SET_SELECTION',
        range: { start: at, end: at },
        caret: at,
    });
    expect(evt.type).toBe('SELECTION_CHANGED');
    return evt;
}

/** Setup: select from `(from, 0)` to `(to, toOffset)` (top-level paragraphs). */
async function select(page: Page, from: Step[], to: Step[], toOffset: number): Promise<void> {
    const start = { path: { steps: from }, offset: 0 };
    const end = { path: { steps: to }, offset: toOffset };
    const evt = await dispatch(page, { type: 'SET_SELECTION', range: { start, end }, caret: end });
    expect(evt.type).toBe('SELECTION_CHANGED');
}

/** Read-back (after the action): each top-level paragraph's list level
 *  (`null` = no list). Moves the caret. */
async function levels(page: Page, count: number): Promise<(number | null)[]> {
    await settle(page);
    const out: (number | null)[] = [];
    for (let i = 0; i < count; i++) out.push((await park(page, top(i), 0)).list_ilvl ?? null);
    return out;
}

/** Click a toolbar button, then give the keyboard back to the editor. */
async function toolbar(page: Page, name: string): Promise<void> {
    /* The toolbar acts on the selection the shell last heard of. */
    await settle(page);
    await (await ribbonTool(page, 'Home', name)).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

/** Put the caret at `(steps, offset)` (setup) and hand the keyboard back. */
async function caretAt(page: Page, steps: Step[], offset: number): Promise<any> {
    const evt = await park(page, steps, offset);
    await page.locator(INPUT).focus();
    return evt;
}

/** A point left of a line's first glyph (the marker gutter of an LTR item):
 *  a click there puts the caret at the line start. */
function beforeStart(r: Rect): { x: number; y: number } {
    return { x: r.x - 6, y: r.y + r.h / 2 };
}

/** The middle of a caret slot, for a click inside the text. */
function inside(r: Rect): { x: number; y: number } {
    return { x: r.x + 2, y: r.y + r.h / 2 };
}

test.describe('Backspace at the start of a list item (#752, oracle C4 / C5)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
        await openText(page, 'a1\na2\na3');
        await select(page, top(0), top(2), 2);
        await toolbar(page, 'Bulleted list');
        /* `a3` becomes a level-2 item through the real Tab key. */
        await caretAt(page, top(2), 0);
        await page.keyboard.press('Tab');
        expect(await levels(page, 3)).toEqual([0, 0, 1]);
    });

    test('removes the bullet, then the indent, then joins', async ({ page }) => {
        await caretAt(page, top(1), 0);
        await page.keyboard.press('Backspace');
        await expect.poll(() => documentText(page)).toBe('a1\na2\na3');
        let back = await caretAt(page, top(1), 0);
        expect(back.list_ilvl ?? null).toBeNull();
        expect(back.paragraph_indent.start_pt).toBe(36);

        await page.keyboard.press('Backspace');
        await expect.poll(() => documentText(page)).toBe('a1\na2\na3');
        back = await caretAt(page, top(1), 0);
        expect(back.paragraph_indent.start_pt).toBe(0);

        await page.keyboard.press('Backspace');
        await expect.poll(() => documentText(page)).toBe('a1a2\na3');

        /* Each press undoes alone: the formatting steps are never part of
           a Backspace burst (#774 groups the presses that DELETE). */
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+z');
        await expect.poll(() => documentText(page)).toBe('a1\na2\na3');
        expect((await caretAt(page, top(1), 0)).paragraph_indent.start_pt).toBe(0);
        await page.keyboard.press('Control+z');
        await settle(page);
        back = await caretAt(page, top(1), 0);
        expect(back.paragraph_indent.start_pt).toBe(36);
        expect(back.list_ilvl ?? null).toBeNull();
        await page.keyboard.press('Control+z');
        await settle(page);
        expect((await caretAt(page, top(1), 0)).list_ilvl).toBe(0);
    });

    test('a level-2 item keeps its indent, then steps it back a level', async ({ page }) => {
        await caretAt(page, top(2), 0);
        await page.keyboard.press('Backspace');
        await expect.poll(() => documentText(page)).toBe('a1\na2\na3');
        let back = await caretAt(page, top(2), 0);
        expect(back.list_ilvl ?? null).toBeNull();
        expect(back.paragraph_indent.start_pt).toBe(54);

        await page.keyboard.press('Backspace');
        await expect.poll(() => documentText(page)).toBe('a1\na2\na3');
        back = await caretAt(page, top(2), 0);
        expect(back.paragraph_indent.start_pt).toBe(36);
    });
});

test.describe('Tab in a list follows Word (#768)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    async function bullets(page: Page): Promise<void> {
        await openText(page, 'e1\ne2\ne3');
        await select(page, top(0), top(2), 2);
        await toolbar(page, 'Bulleted list');
    }

    test("E2 — a click inside an item's text then Tab inserts a tab character", async ({ page }) => {
        await bullets(page);
        const target = inside((await park(page, top(1), 1)).caret);
        await caretAt(page, top(0), 0);
        await burst(page, [{ pointerdown: target }, { pointerup: true }, { key: 'Tab' }]);
        await expect.poll(() => documentText(page)).toBe('e1\ne\t2\ne3');
        expect(await levels(page, 3)).toEqual([0, 0, 0]);
    });

    test("E3 — Tab at the start of the list's first item moves the whole list", async ({ page }) => {
        await bullets(page);
        const before = (await park(page, top(1), 0)).paragraph_indent.start_pt;
        expect(before).toBe(36);
        const target = beforeStart((await park(page, top(0), 0)).caret);
        await caretAt(page, top(2), 2);
        await burst(page, [{ pointerdown: target }, { pointerup: true }, { key: 'Tab' }]);
        await settle(page);
        expect(await levels(page, 3)).toEqual([0, 0, 0]);
        for (let i = 0; i < 3; i++) {
            expect((await park(page, top(i), 0)).paragraph_indent.start_pt).toBe(54);
        }
        expect(await documentText(page)).toBe('e1\ne2\ne3');
    });

    test('M2 — Shift+Enter inside an item, then Tab, inserts a tab character', async ({ page }) => {
        await bullets(page);
        await caretAt(page, top(1), 2);
        await page.keyboard.press('Shift+Enter');
        await page.keyboard.press('Tab');
        await page.keyboard.type('x');
        await expect.poll(async () => (await documentText(page)).includes('\tx')).toBe(true);
        expect(await levels(page, 3)).toEqual([0, 0, 0]);
    });

    test("M3 — Tab at an item's start in a table cell demotes it", async ({ page }) => {
        await openText(page, 'head');
        const t = await dispatch(page, { type: 'INSERT_TABLE', at: { steps: top(1) }, rows: 1, cols: 2 });
        expect(t.type).not.toBe('ERROR');
        const cellPara = (idx: number): Step[] => [
            { kind: 'BLOCK', idx: 1 },
            { kind: 'CELL', row: 0, col: 0 },
            { kind: 'BLOCK', idx },
        ];
        await caretAt(page, cellPara(0), 0);
        await page.keyboard.type('i1');
        await page.keyboard.press('Enter');
        await page.keyboard.type('i2');
        await settle(page);
        await select(page, cellPara(0), cellPara(1), 2);
        await toolbar(page, 'Numbered list');
        const text = await documentText(page);
        const target = beforeStart((await park(page, cellPara(1), 0)).caret);
        await caretAt(page, top(0), 0);
        await burst(page, [{ pointerdown: target }, { pointerup: true }, { key: 'Tab' }]);
        await settle(page);
        expect(await documentText(page)).toBe(text);
        expect((await park(page, cellPara(1), 0)).list_ilvl).toBe(1);
        expect((await park(page, cellPara(0), 0)).list_ilvl).toBe(0);
    });
});

test.describe('Enter / Tab / Shift+Tab at automation speed (#769, oracle E7)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    /* The oracle's exact sequence, as ONE synchronous burst: no engine reply
       can land between two keys, so a level change that used the shell's
       mirrored caret would hit the previous item (the reported
       `5. p1 / i. p2 / 6. p3 / a. p4`). */
    test('Enter, Tab, p2, Enter, Tab, p3, Enter, Shift+Tab ×2, p4 build 1. / a. / i. / 2.', async ({
        page,
    }) => {
        await openText(page, 'p1');
        await park(page, top(0), 2);
        await toolbar(page, 'Numbered list');
        await caretAt(page, top(0), 2);
        await burst(page, [
            'ENTER',
            { key: 'Tab' },
            'p2',
            'ENTER',
            { key: 'Tab' },
            'p3',
            'ENTER',
            { key: 'Tab', shift: true },
            { key: 'Tab', shift: true },
            'p4',
        ]);
        expect(await documentText(page)).toBe('p1\np2\np3\np4');
        expect(await levels(page, 4)).toEqual([0, 1, 2, 0]);
    });
});

test.describe('Numbering options: Continue / Restart (#744)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    async function numbering(page: Page, item: 'Continue numbering' | 'Restart at 1'): Promise<void> {
        await settle(page);
        await page.getByRole('button', { name: 'Numbering options', exact: true }).click();
        await page.getByRole('menuitem', { name: item, exact: true }).click();
        await settle(page);
    }

    test('Continue numbering joins the previous list; Restart at 1 starts again', async ({ page }) => {
        await openText(page, 'a\nb\nc\nplain\nd\ne');
        await select(page, top(0), top(2), 1);
        await toolbar(page, 'Numbered list');
        await select(page, top(4), top(5), 1);
        await toolbar(page, 'Numbered list');
        expect((await savedMarkers(page)).map((p) => p.marker)).toEqual(['1.', '2.', '3.', null, '1.', '2.']);

        await park(page, top(4), 1);
        await numbering(page, 'Continue numbering');
        expect((await savedMarkers(page)).map((p) => p.marker)).toEqual(['1.', '2.', '3.', null, '4.', '5.']);

        await park(page, top(1), 0);
        await numbering(page, 'Restart at 1');
        expect((await savedMarkers(page)).map((p) => p.marker)).toEqual(['1.', '1.', '2.', null, '3.', '4.']);
    });

    test('the numbering items are disabled outside a list', async ({ page }) => {
        await openText(page, 'plain');
        await park(page, top(0), 0);
        await settle(page);
        await page.getByRole('button', { name: 'Numbering options', exact: true }).click();
        await expect(page.getByRole('menuitem', { name: 'Restart at 1', exact: true })).toBeDisabled();
        await expect(page.getByRole('menuitem', { name: 'Continue numbering', exact: true })).toBeDisabled();
        await page.keyboard.press('Escape');
    });
});

test.describe('An RTL numbered paragraph (#778, oracle J6)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    test('is indented from the right with its number in the right-hand gutter', async ({ page }) => {
        await openText(page, 'مرحبا كتب\nمرحبا');
        await park(page, top(0), 0);
        await toolbar(page, 'Numbered list');
        await settle(page);
        const item = await park(page, top(0), 0);
        expect(item.paragraph_direction).toBe('Rtl');
        expect(item.list_ilvl).toBe(0);
        /* The list indent is the logical START — the right side. */
        expect(item.paragraph_indent.start_pt).toBe(36);
        expect(item.paragraph_indent.end_pt).toBe(0);
        /* Offset 0 of an RTL line is its RIGHT edge. The plain RTL paragraph
           below starts at the right margin; the item 36 pt (48 CSS px) left
           of it. */
        const itemRight = (item.caret as Rect).x;
        const plain = await park(page, top(1), 0);
        const margin = (plain.caret as Rect).x;
        const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
        expect(margin - itemRight).toBeGreaterThan(40 * dpr);
        /* The number is painted in that gutter, right of the text. */
        const r = item.caret as Rect;
        const points: Array<{ x: number; y: number }> = [];
        for (let x = Math.ceil(itemRight + 2); x < margin; x++) {
            for (const f of [0.35, 0.5, 0.65]) points.push({ x, y: Math.round(r.y + r.h * f) });
        }
        const pixels: Array<[number, number, number, number] | null> = await page.evaluate(
            (pts) => (window as any).__engineClient.probePagePixels(0, pts),
            points,
        );
        const ink = pixels.filter((p) => p !== null && p[3] > 0 && (p[0] < 200 || p[1] < 200 || p[2] < 200));
        expect(ink.length).toBeGreaterThan(0);
    });
});
