import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, ribbonTool, settle } from './helpers/editor';
import { savedMarkers } from './helpers/lists';

/* Lists, the Tab key and comments through the REAL shell:
 *
 * - Issue #664 — Tab / Shift+Tab are decided by the ENGINE (`TAB_KEY`,
 *   resolved against its live selection). The shell used to pick the
 *   command and its range from its mirror of the last SELECTION_CHANGED,
 *   which lags the queue. Each race is ONE synchronous `burst` (CLAUDE.md
 *   #310): Enter then Tab must demote the NEW item; a click at a list
 *   item's start then Tab must demote it (not insert a tab); a click into a table
 *   cell then Tab must move to the next cell. Shown to fail against the
 *   pre-#664 `HiddenInput` Tab branch (mirror `caretLogical()` /
 *   `listIlvl()`).
 * - Issues #672 / #690 — a list / comment command that changes nothing
 *   takes no undo step: after Ctrl+Z, Shift+Tab on a top-level item, the
 *   toolbar's "Remove list" on plain text, or a second Delete of the same
 *   comment leave the history alone (Ctrl+Y still redoes; one Ctrl+Z
 *   brings the deleted comment back), and the rail ignores the second
 *   press of a double-clicked Delete (no error toast).
 * - Issue #689 — the toolbar's Numbered list continues the list of an
 *   adjacent paragraph and otherwise starts a NEW list counting from 1
 *   (the Word for the web case: `n1`, `n2`, a plain paragraph, then `n3`
 *   shows `1.`), instead of continuing the first list's count. Markers are
 *   resolved from the saved package's own `numId` / `numbering.xml`.
 *
 * `__dispatch` is used for setup and read-back only. */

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
 *  engine's reply (its caret rect is page-0 local device px). */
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

/** Setup: select `[from, to]` (top-level paragraphs). */
async function select(page: Page, from: number, to: number, toOffset: number): Promise<void> {
    const start = { path: { steps: top(from) }, offset: 0 };
    const end = { path: { steps: top(to) }, offset: toOffset };
    const evt = await dispatch(page, { type: 'SET_SELECTION', range: { start, end }, caret: end });
    expect(evt.type).toBe('SELECTION_CHANGED');
}

/** Read-back (after the action): the list level of each top-level
 *  paragraph (`null` = not a list item). Moves the caret. */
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

/** The middle of a caret slot, for a click (page-0 local device px). */
function inside(r: Rect): { x: number; y: number } {
    return { x: r.x + 2, y: r.y + r.h / 2 };
}

test.describe('Tab is decided by the engine (#664)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    test('Enter then Tab demotes the NEW list item', async ({ page }) => {
        await openText(page, 'item');
        await park(page, top(0), 4);
        await toolbar(page, 'Bulleted list');
        expect(await levels(page, 1)).toEqual([0]);
        await park(page, top(0), 4);
        await page.locator(INPUT).focus();
        await burst(page, ['ENTER', { key: 'Tab' }]);
        expect(await levels(page, 2)).toEqual([0, 1]);
    });

    test('Enter, Tab, typing, Enter, Shift+Tab in one burst act on the item the caret is in', async ({
        page,
    }) => {
        await openText(page, 'item');
        await park(page, top(0), 4);
        await toolbar(page, 'Bulleted list');
        await park(page, top(0), 4);
        await page.locator(INPUT).focus();
        await burst(page, ['ENTER', { key: 'Tab' }, 'x', 'ENTER', { key: 'Tab', shift: true }, 'y']);
        expect(await documentText(page)).toBe('item\nx\ny');
        expect(await levels(page, 3)).toEqual([0, 1, 0]);
    });

    /* Issue #768 — only a Tab at the item's START changes its level (a
       Tab inside its text is a tab character: list-edit-keys.spec.ts). */
    test("a click at a list item's start then Tab demotes it (no tab character)", async ({ page }) => {
        await openText(page, 'plain\nitem\nnext');
        await select(page, 1, 2, 4);
        await toolbar(page, 'Bulleted list');
        /* `next`, not the list's first item (Tab there moves the whole
           list, issue #768). */
        const r = (await park(page, top(2), 0)).caret as Rect;
        /* Left of the first glyph (in the marker's gutter): the line start. */
        const target = { x: r.x - 6, y: r.y + r.h / 2 };
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await burst(page, [{ pointerdown: target }, { pointerup: true }, { key: 'Tab' }]);
        expect(await levels(page, 3)).toEqual([null, 0, 1]);
        expect(await documentText(page)).toBe('plain\nitem\nnext');
    });

    test('a click into a table cell then Tab moves to the next cell', async ({ page }) => {
        await openText(page, 'head');
        const t = await dispatch(page, {
            type: 'INSERT_TABLE',
            at: { steps: top(1) },
            rows: 1,
            cols: 2,
        });
        expect(t.type).not.toBe('ERROR');
        const cell = (col: number): Step[] => [
            { kind: 'BLOCK', idx: 1 },
            { kind: 'CELL', row: 0, col },
            { kind: 'BLOCK', idx: 0 },
        ];
        const target = inside((await park(page, cell(0), 0)).caret);
        await park(page, top(0), 4);
        await page.locator(INPUT).focus();
        await burst(page, [{ pointerdown: target }, { pointerup: true }, { key: 'Tab' }, 'Z']);
        await settle(page);
        /* `head`, then the row: the empty first cell, `Z` in the second. */
        expect((await documentText(page)).split('\n')).toEqual(['head', '\tZ', '']);
    });
});

test.describe('a list or comment command that changes nothing takes no undo step (#672 / #690)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    test('Shift+Tab on a top-level item keeps the redo', async ({ page }) => {
        await openText(page, 'alpha');
        await park(page, top(0), 0);
        await toolbar(page, 'Bulleted list');
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await page.keyboard.type('x');
        await expect.poll(() => documentText(page)).toBe('xalpha');
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+z');
        await expect.poll(() => documentText(page)).toBe('alpha');
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await page.keyboard.press('Shift+Tab');
        await settle(page);
        await page.keyboard.press('Control+y');
        await expect.poll(() => documentText(page)).toBe('xalpha');
    });

    test('Remove list on plain text keeps the redo', async ({ page }) => {
        await openText(page, 'alpha');
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await page.keyboard.type('x');
        await expect.poll(() => documentText(page)).toBe('xalpha');
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+z');
        await expect.poll(() => documentText(page)).toBe('alpha');
        await park(page, top(0), 0);
        await toolbar(page, 'Remove list');
        await page.keyboard.press('Control+y');
        await expect.poll(() => documentText(page)).toBe('xalpha');
    });

    test('a second Delete of the same comment takes no undo step', async ({ page }) => {
        await openText(page, 'alpha beta');
        const ins = await dispatch(page, {
            type: 'INSERT_COMMENT',
            range: {
                start: { path: { steps: top(0) }, offset: 0 },
                end: { path: { steps: top(0) }, offset: 5 },
            },
            text: 'note',
            author: 'A',
        });
        expect(ins.type).not.toBe('ERROR');
        const comments = () =>
            page.evaluate(async () => ((await (window as any).__engineClient.commentsSnapshot()) as unknown[]).length);
        await expect.poll(comments).toBe(1);
        const del = page.locator('.nge-cm__card').first().getByRole('button', { name: 'Delete comment' });
        await expect(del).toBeVisible();
        /* Every error the engine answers from here on. */
        await page.evaluate(() => {
            const w = window as any;
            w.__deleteErrors = [];
            w.__engineClient.subscribe((e: any) => {
                if (e.type === 'ERROR') w.__deleteErrors.push(e.kind ?? e.message);
            });
        });
        /* A double click: both presses reach the rail before the first reply. */
        await del.evaluate((b: HTMLButtonElement) => {
            b.click();
            b.click();
        });
        await expect.poll(comments).toBe(0);
        await settle(page);
        /* The rail ignored the second press (its Delete was in flight): no
           delete of a vanished id reached the engine, so no "no longer
           exists" toast. Read once, after the round-trip behind both
           presses — a retrying assertion would wait the 4 s toast out. */
        expect(await page.evaluate(() => (window as any).__deleteErrors)).toEqual([]);
        expect(await page.getByText('no longer exists').count()).toBe(0);
        await park(page, top(0), 0);
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+z');
        await expect.poll(comments).toBe(1);
    });
});

test.describe('Numbered list continues an adjacent list or starts a new one (#689)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
    });

    /* Observed live in Word for the web (the owner's behaviour reference,
       2026-12-23): `n3` shows `1.` — its neighbour is a plain paragraph. */
    test('numbering after a plain paragraph starts again at 1 (Word for the web)', async ({ page }) => {
        await openText(page, '');
        await park(page, top(0), 0);
        await toolbar(page, 'Numbered list');
        await page.keyboard.type('n1');
        await page.keyboard.press('Enter');
        await page.keyboard.type('n2');
        await page.keyboard.press('Enter');
        /* Enter in the empty item leaves the list. */
        await page.keyboard.press('Enter');
        await page.keyboard.type('Plain');
        await page.keyboard.press('Enter');
        await toolbar(page, 'Numbered list');
        await page.keyboard.type('n3');
        expect(await savedMarkers(page)).toEqual([
            { text: 'n1', marker: '1.' },
            { text: 'n2', marker: '2.' },
            { text: 'Plain', marker: null },
            { text: 'n3', marker: '1.' },
        ]);
    });

    test('a second list away from the first counts from 1; a paragraph next to a list continues it', async ({
        page,
    }) => {
        await openText(page, 'one\ntwo\nplain\nthree\nfour\nfive');
        await select(page, 0, 1, 3);
        await toolbar(page, 'Numbered list');
        await select(page, 3, 4, 4);
        await toolbar(page, 'Numbered list');
        /* `five` sits right after the second list: it continues it. */
        await park(page, top(5), 0);
        await toolbar(page, 'Numbered list');
        expect((await savedMarkers(page)).map((p) => p.marker)).toEqual(['1.', '2.', null, '1.', '2.', '3.']);
    });
});
