import { expect, test, type Page } from '@playwright/test';
import { caret, ink, withPictures } from './helpers/arabic';
import { firePaste } from './helpers/clipboard';
import { boot, burst, scrollViewportTo, settle, viewAtRest } from './helpers/editor';
import { caretVisible } from './helpers/selection';

/* Issue #1451 - of a long document only the first pages are laid out. An edit
 * that took the caret behind them left it on page 1, the window with it, and
 * nobody saw what was typed next. */

const LINES = Array.from({ length: 600 }, (_, i) => `pasted line ${i + 1}`).join('\n');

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
        Array.from({ length: 9 }, () => ({ key: 'Enter', ctrl: true })),
    );
    expect((await seen(page)).page).toBe(9);
    await read(page, 'typed');
});

/* Ctrl+A stays where it is and lays out nothing; the pages one scrolls to then
 * are selected like the ones before. */
test('all of a long text is selected on the pages one scrolls to', async ({ page }) => {
    test.setTimeout(90_000);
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

    const selected = (idx: number): Promise<number> =>
        page.locator(`.editor-page[data-page-index="${idx}"] .selection-rect`).count();
    await page.keyboard.press('Control+a');
    await settle(page);
    const lines = await selected(0);
    expect(lines).toBeGreaterThan(20);
    expect(await selected(6), 'this page is not there yet').toBe(0);

    const height = await page.evaluate(
        () => document.querySelector('.editor-page')!.getBoundingClientRect().height,
    );
    const { scrollTop } = await scrollViewportTo(page, 6 * height);
    await expect.poll(() => selected(6)).toBe(lines);
    await viewAtRest(page);
    expect(scrollTop).toBeCloseTo(6 * height, -1);
});
