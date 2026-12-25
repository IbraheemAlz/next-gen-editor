import { expect, test, type Page } from '@playwright/test';
import { caret, ink, withPictures } from './helpers/arabic';
import { firePaste } from './helpers/clipboard';
import {
    boot,
    burst,
    scrollViewportTo,
    settle,
    viewAtRest,
    viewportScroll,
} from './helpers/editor';
import { caretVisible } from './helpers/selection';

/* Issue #1451 - of a long document only the first pages are laid out. An edit
 * that took the caret behind them left it on page 1, the window with it, and
 * nobody saw what was typed next. */

const LINES = Array.from({ length: 600 }, (_, i) => `pasted line ${i + 1}`).join('\n');

/** The editor with these lines in it, the caret at their start. */
async function openLines(page: Page): Promise<void> {
    await boot(page);
    await page.evaluate(async (text) => {
        const evt = await (window as any).__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new TextEncoder().encode(text),
            format: 'plain_text',
            name: 'long.txt',
        });
        if (evt.type !== 'DOCUMENT_LOADED') throw new Error(JSON.stringify(evt));
    }, LINES);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await settle(page);
}

/** How many lines of page `idx` are drawn as selected. */
const selectedOn = (page: Page, idx: number): Promise<number> =>
    page.locator(`.editor-page[data-page-index="${idx}"] .selection-rect`).count();

/** The window has come to rest with the caret in it: where that is. */
async function seen(page: Page): Promise<NonNullable<Awaited<ReturnType<typeof caret>>>> {
    await viewAtRest(page);
    expect(await caretVisible(page), 'the caret is in the window').toBe(true);
    return (await caret(page))!;
}

/** Types `text`; the letters are painted where the caret went along. */
async function read(page: Page, text: string): Promise<void> {
    const from = await seen(page);
    await page.keyboard.type(text);
    const to = await seen(page);
    expect([to.page, to.y]).toEqual([from.page, from.y]);
    const box = { left: from.x, right: to.x, top: to.y, bottom: to.y + to.h };
    const shapes = await ink(page, box, to.page);
    expect(shapes.length, `«${text}» is painted`).toBeGreaterThanOrEqual(text.length - 1);
}

test('the window goes with the caret behind 600 pasted lines, and back', async ({ page }) => {
    test.setTimeout(120_000);
    await withPictures(page);
    await boot(page);
    const start = await seen(page);

    const reply = await firePaste(page, { 'text/plain': LINES });
    expect(reply.type).toBe('SELECTION_CHANGED');
    const end = await seen(page);
    expect(end.page).toBeGreaterThan(8);
    await read(page, 'typed');

    /* The letters, then the lines, and the lines again. */
    await page.keyboard.press('Control+z');
    expect(await seen(page)).toEqual(end);
    await page.keyboard.press('Control+z');
    expect(await seen(page)).toEqual(start);
    await page.keyboard.press('Control+y');
    expect(await seen(page)).toEqual(end);

    await page.keyboard.press('Control+Home');
    expect((await seen(page)).page).toBe(0);
    await page.keyboard.press('Control+End');
    expect((await seen(page)).page).toBe(end.page);
});

test('nine page breaks in a row end on page 10', async ({ page }) => {
    test.setTimeout(90_000);
    await withPictures(page);
    await boot(page);
    await burst(
        page,
        Array.from({ length: 9 }, () => ({ key: 'Enter', code: 'Enter', ctrl: true })),
    );
    expect((await seen(page)).page).toBe(9);
    await read(page, 'typed');
});

/* Ctrl+A stays where it is and lays out nothing; the pages one scrolls to then
 * are selected like the ones before. */
test('all of a long text is selected on the pages one scrolls to', async ({ page }) => {
    test.setTimeout(90_000);
    await openLines(page);
    await page.keyboard.press('Control+a');
    await viewAtRest(page);
    const lines = await selectedOn(page, 0);
    expect(lines).toBeGreaterThan(20);
    expect((await viewportScroll(page)).scrollTop).toBe(0);
    expect(await selectedOn(page, 6), 'this page is not there yet').toBe(0);

    const height = await page.evaluate(
        () => document.querySelector('.editor-page')!.getBoundingClientRect().height,
    );
    const { scrollTop } = await scrollViewportTo(page, 6 * height);
    await expect.poll(() => selectedOn(page, 6)).toBe(lines);
    await viewAtRest(page);
    expect((await viewportScroll(page)).scrollTop).toBe(scrollTop);
});

/* What an Undo gives back is selected, and the caret is at its far end: the
 * window went there, ten pages from what one was looking at. */
test('an Undo that selects long text again shows it, not its end', async ({ page }) => {
    test.setTimeout(90_000);
    await openLines(page);
    await page.keyboard.press('Control+End');
    await seen(page);
    for (const change of ['Control+b', 'Delete']) {
        await page.keyboard.press('Control+Home');
        expect((await seen(page)).page).toBe(0);
        const { scrollTop } = await viewportScroll(page);
        await page.keyboard.press('Control+a');
        await page.keyboard.press(change);
        await page.keyboard.press('Control+z');
        await viewAtRest(page);
        expect((await viewportScroll(page)).scrollTop, change).toBe(scrollTop);
        expect(await selectedOn(page, 0), change).toBeGreaterThan(20);
    }

    /* Deleted out of sight: the window goes to where the text begins. */
    await page.evaluate(async () => {
        const at = (idx: number) => ({ path: { steps: [{ kind: 'BLOCK', idx }] }, offset: 0 });
        const range = { start: at(300), end: at(500) };
        await (window as any).__dispatch({ type: 'SET_SELECTION', range, caret: at(500) });
    });
    await page.keyboard.press('Delete');
    await page.keyboard.press('Control+Home');
    expect((await seen(page)).page).toBe(0);
    await page.keyboard.press('Control+z');
    await viewAtRest(page);
    const [first, window] = await page.evaluate(() => {
        const box = (selector: string) => {
            const { top, bottom } = document.querySelector(selector)!.getBoundingClientRect();
            return { top, bottom };
        };
        return [box('.selection-rect'), box('.editor-viewport')] as const;
    });
    expect(first.top).toBeGreaterThanOrEqual(window.top);
    expect(first.bottom).toBeLessThanOrEqual(window.bottom);
});
