import { test, expect, type Locator, type Page } from '@playwright/test';
import {
    boot,
    documentText,
    scrollViewportTo,
    settle,
    viewAtRest,
    viewportScroll,
} from './helpers/editor';

/* Issue #1448 — a drag held at the upper or lower edge of the view scrolls it,
 * with the real mouse and without another event of it: Playwright's mouse on
 * the page's canvas -> `pointer.ts` -> `edge-scroll.ts`. Both drags that use
 * it, both directions, and what ends it. The speed is a unit test
 * (`edge-scroll.test.ts`). */

test.use({ viewport: { width: 1280, height: 700 } });

/** Below the window. */
const OUTSIDE = 730;
const ROWS = 300;
/** `row 007 alpha beta`, each a paragraph: seven pages. */
const row = (n: number): string => `row ${String(n).padStart(3, '0')} alpha beta`;
const DOC = Array.from({ length: ROWS }, (_, i) => row(i + 1)).join('\n');

interface Spot {
    x: number;
    y: number;
}

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

async function openRows(page: Page): Promise<void> {
    await boot(page);
    const bytes = new TextEncoder().encode(DOC);
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes,
        format: 'plain_text',
        name: 'rows.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await viewAtRest(page);
}

/** In front of a byte of a row, in the window; the row comes into view. */
async function spot(page: Page, n: number, offset: number): Promise<Spot> {
    const at = { path: { steps: [{ kind: 'BLOCK', idx: n - 1 }] }, offset };
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await viewAtRest(page);
    const box = (await page.locator('.caret').boundingBox())!;
    return { x: box.x, y: box.y + box.height / 2 };
}

const selectedText = (page: Page): Promise<string> =>
    page.evaluate(async () => {
        const clip = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return clip.type === 'CLIPBOARD_PAYLOAD' ? (clip.plain as string) : `<${clip.type}>`;
    });

const scrolled = async (page: Page): Promise<number> => (await viewportScroll(page)).scrollTop;

/** The view, in the window. */
const view = (page: Page): Promise<{ top: number; bottom: number }> =>
    page.evaluate(() => {
        const el = document.querySelector('.editor-viewport')!;
        const { top } = el.getBoundingClientRect();
        return { top, bottom: top + el.clientHeight };
    });

/** The row the engine finds at a place in the window. */
const rowAt = (page: Page, x: number, y: number): Promise<number> =>
    page.evaluate(
        async ([x, y]) => {
            const away = (r: DOMRect) => Math.max(r.top - y!, y! - r.bottom, 0);
            const [card] = [...document.querySelectorAll<HTMLElement>('.editor-page')].sort(
                (a, b) => away(a.getBoundingClientRect()) - away(b.getBoundingClientRect()),
            );
            const { left, top } = card!.getBoundingClientRect();
            const dpr = window.devicePixelRatio;
            const evt = await (window as any).__dispatch({
                type: 'HIT_TEST_IN_PAGE',
                page: Number(card!.dataset.pageIndex),
                at: { x: (x! - left) * dpr, y: (y! - top) * dpr },
            });
            return evt.pos.path.steps[0].idx + 1;
        },
        [x, y],
    );

/** Takes hold at `from` and goes to `to`, the button down. */
async function pull(page: Page, from: Spot, to: Spot): Promise<void> {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 8 });
}

/** The view stands, for longer than any step takes. */
async function stands(page: Page, what: string): Promise<number> {
    await settle(page);
    const at = await scrolled(page);
    await page.waitForTimeout(400);
    expect(await scrolled(page), what).toBe(at);
    return at;
}

test('marked text goes on over the pages, until the button comes up', async ({ page }) => {
    await openRows(page);
    const from = await spot(page, 3, 4);
    const { bottom } = await view(page);
    await pull(page, from, { x: from.x + 40, y: OUTSIDE });
    /* The pointer rests. */
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(2_400);
    await page.mouse.up();
    await stands(page, 'behind the release');

    /* From the press to the row at the lower edge of the view; those behind
       it, where the pointer is, nobody sees. */
    const rows = (await selectedText(page)).split('\n');
    expect(rows[0]).toBe(row(3).slice(4));
    expect(rows.slice(1, -1)).toEqual(rows.slice(1, -1).map((_, i) => row(i + 4)));
    expect(rows.length + 2).toBe(await rowAt(page, from.x + 40, bottom - 1));
    expect(rows.length).toBeGreaterThan(90);
});

test('upwards to the beginning, the pointer outside the window', async ({ page }) => {
    await openRows(page);
    const from = await spot(page, 120, 7);
    expect(await scrolled(page)).toBeGreaterThan(1_500);
    await pull(page, from, { x: from.x, y: -30 });
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBe(0);
    await settle(page);
    const text = await selectedText(page);
    expect(text.startsWith(`${row(1).slice(7)}\n${row(2)}\n`)).toBe(true);
    expect(text.endsWith(`\n${row(119)}\n${row(120).slice(0, 7)}`)).toBe(true);
    /* At the end of the way nothing is asked any more. */
    const sent = (): Promise<unknown> =>
        page.evaluate(() => JSON.stringify((window as any).__engineClient.sentWrites));
    const before = await sent();
    await page.waitForTimeout(400);
    expect(await sent()).toBe(before);
    await page.mouse.up();
    /* The button is up: the way back marks nothing. */
    await page.mouse.move(from.x, 400, { steps: 4 });
    await settle(page);
    expect(await selectedText(page)).toBe(text);
});

test('by whole words behind a double press', async ({ page }) => {
    await openRows(page);
    const from = await spot(page, 3, 10);
    const { bottom } = await view(page);
    await page.mouse.move(from.x + 3, from.y);
    await page.mouse.down({ clickCount: 1 });
    await page.mouse.up({ clickCount: 1 });
    await page.mouse.down({ clickCount: 2 });
    await page.mouse.move(from.x + 3, bottom + 14, { steps: 8 });
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(1_200);
    await page.mouse.up({ clickCount: 2 });
    await stands(page, 'behind the release');
    const rows = (await selectedText(page)).split('\n');
    expect(rows[0]).toBe('alpha beta');
    expect(rows.length).toBeGreaterThan(45);
    expect(rows.at(-1)).toMatch(/^row \d{3} alpha ?$/);
});

test('Escape ends it and leaves what is marked', async ({ page }) => {
    await openRows(page);
    const from = await spot(page, 3, 4);
    const { bottom } = await view(page);
    await pull(page, from, { x: from.x, y: bottom + 8 });
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(300);
    await page.keyboard.press('Escape');
    const at = await stands(page, 'behind Escape');
    const text = await selectedText(page);
    expect(text.split('\n').length).toBeGreaterThan(15);
    /* The button is still down. */
    await page.mouse.move(from.x + 30, bottom + 12, { steps: 4 });
    expect(await stands(page, 'the next move')).toBe(at);
    await page.mouse.up();
    await settle(page);
    expect(await selectedText(page)).toBe(text);
});

test('nothing scrolls inside the view, nor along its last line', async ({ page }) => {
    await openRows(page);
    const from = await spot(page, 3, 4);
    const { top, bottom } = await view(page);
    await pull(page, from, { x: from.x + 60, y: bottom - 20 });
    expect(await stands(page, 'above the lower edge')).toBe(0);
    await page.mouse.move(from.x, top + 60, { steps: 4 });
    expect(await stands(page, 'and further up')).toBe(0);
    await page.mouse.up();

    /* A press at the edge itself, and a hand that is not quite steady. */
    await pull(page, { x: from.x, y: bottom - 3 }, { x: from.x + 60, y: bottom - 1 });
    expect(await stands(page, 'along the last line')).toBe(0);
    await page.mouse.move(from.x + 60, bottom + 12, { steps: 3 });
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(40);
    await page.mouse.up();
    await stands(page, 'behind the release');
});

const line = (page: Page): Locator => page.locator('.drop-caret');

test('selected text is taken from the first page to the third', async ({ page }) => {
    await openRows(page);
    const word = await spot(page, 3, 10);
    const { x } = await spot(page, 3, 0);
    const { top, bottom } = await view(page);
    await page.mouse.dblclick(word.x + 4, word.y);
    await expect.poll(() => selectedText(page)).toBe('alpha ');
    /* Outside the window there is no place for it, but the way goes on. */
    await pull(page, { x: word.x + 4, y: word.y }, { x, y: OUTSIDE });
    await expect(page.locator('.editor-canvas--no-drop')).toHaveCount(1);
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(2_400);
    /* At the edge inside the view its line keeps up with the page. */
    await page.mouse.move(x, bottom - 2, { steps: 3 });
    const before = await scrolled(page);
    await expect.poll(() => scrolled(page)).toBeGreaterThan(before + 40);
    await expect
        .poll(async () => ((await line(page).boundingBox())?.y ?? 0) > bottom - 60)
        .toBe(true);

    await page.mouse.move(x, (top + bottom) / 2, { steps: 4 });
    const at = await stands(page, 'inside the view');
    await expect(line(page)).toBeVisible();
    const there = (await line(page).boundingBox())!;
    await page.mouse.up();
    /* It stands where its line stood, selected, and the view stays. */
    const moved = page.locator('.selection-rect').first();
    /* No box: the word's old place was still marked, and goes just now. */
    await expect
        .poll(async () => Math.abs(((await moved.boundingBox())?.y ?? Infinity) - there.y))
        .toBeLessThan(6);
    expect(await selectedText(page)).toBe('alpha ');
    expect(await scrolled(page)).toBe(at);
    const rows = (await documentText(page)).split('\n');
    expect(rows[2]).toBe('row 003 beta');
    const with2 = rows.findIndex((text) => /^alpha row \d{3} alpha beta$/.test(text));
    expect(with2).toBeGreaterThan(100);
});

test('dragged text stays where it was with Escape, and let go outside the window', async ({
    page,
}) => {
    await openRows(page);
    const word = await spot(page, 3, 10);
    const { bottom } = await view(page);
    const on = { x: word.x + 4, y: word.y };
    await page.mouse.dblclick(on.x, on.y);
    await expect.poll(() => selectedText(page)).toBe('alpha ');
    await pull(page, on, { x: word.x, y: bottom + 8 });
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(300);
    await page.keyboard.press('Escape');
    const at = await stands(page, 'behind Escape');
    await page.mouse.move(word.x + 30, bottom + 12, { steps: 4 });
    expect(await stands(page, 'the next move')).toBe(at);
    await page.mouse.up();

    await scrollViewportTo(page, 0);
    await pull(page, on, { x: word.x, y: OUTSIDE });
    await expect.poll(() => scrolled(page), { timeout: 20_000 }).toBeGreaterThan(300);
    await page.mouse.up();
    await stands(page, 'behind the release');
    expect(await selectedText(page)).toBe('alpha ');
    expect(await documentText(page)).toBe(DOC);
});
