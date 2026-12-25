import { test, expect, type Page } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { boot, documentText, scrollViewportTo, settle, viewAtRest } from './helpers/editor';

/* Issue #922 - the browser holds a canvas and its overlays for the pages
 * around the view alone, so a key costs the same however many pages are laid
 * out. The cards of the other pages stay: the scrollbar and every page's place
 * depend on them.
 *
 * Evidence: the DOM, and the opaque ink of each surface the worker holds
 * (`probePageInk`; headless Chrome composites no canvas). */

const PERF_50P = fileURLToPath(new URL('../../tests/perf/50p.docx', import.meta.url));

const cards = (page: Page) => page.locator('.editor-page');
const counter = (page: Page) => page.getByRole('button', { name: /Go to page$/ });

/** The pages (from 0) that hold a canvas. */
const withCanvas = (page: Page): Promise<number[]> =>
    page.evaluate(() =>
        [...document.querySelectorAll('.editor-page')].flatMap((card, i) =>
            card.querySelector('canvas.editor-canvas') ? [i] : [],
        ),
    );

const ink = (page: Page): Promise<Record<number, number>> =>
    page.evaluate(() => (window as any).__engineClient.probePageInk());

async function goToPage(page: Page, n: number): Promise<void> {
    await counter(page).click();
    await page.getByRole('dialog', { name: 'Go to page' }).getByRole('textbox').fill(String(n));
    await page.keyboard.press('Enter');
    await expect(counter(page)).toHaveText(new RegExp(`^Page ${n} of \\d+`), { timeout: 30_000 });
}

/** The 50-page document, laid out past page 45, with page 45 in view. */
async function openAtPage45(page: Page): Promise<void> {
    await boot(page);
    await page.locator('.nge-fm input[type="file"]').setInputFiles(PERF_50P);
    await expect(page.locator('.a11y-mirror')).toContainText('Paragraph 00000');
    await settle(page);
    await goToPage(page, 45);
    /* The counter names the caret's page (issue #850), its card comes with the paint. */
    await expect.poll(() => cards(page).count()).toBeGreaterThanOrEqual(45);
    await viewAtRest(page);
}

test('only the pages around the view hold a canvas, wherever the view goes', async ({ page }) => {
    test.setTimeout(120_000);
    await openAtPage45(page);

    await expect.poll(async () => (await withCanvas(page)).length).toBeLessThan(10);
    const shown = await withCanvas(page);
    expect(shown).toContain(0);
    expect(shown).toContain(44);
    /* The worker holds the same surfaces, painted. */
    await expect
        .poll(async () => Object.entries(await ink(page)).flatMap(([i, n]) => (n > 0 ? [Number(i)] : [])))
        .toEqual(await withCanvas(page));

    /* The whole document by the scrollbar, half a page at a time. */
    const { scrollHeight } = await scrollViewportTo(page, 1);
    for (let top = 1; top < scrollHeight - 1_500; top += 4_321) {
        await scrollViewportTo(page, top);
        const seen = await page.evaluate(() => {
            const view = document.querySelector('.editor-viewport')!.getBoundingClientRect();
            return [...document.querySelectorAll('.editor-page')].flatMap((card, i) => {
                const r = card.getBoundingClientRect();
                return r.bottom > view.top && r.top < view.bottom ? [i] : [];
            });
        });
        expect(seen.length).toBeGreaterThan(0);
        await expect
            .poll(async () => {
                const painted = await ink(page);
                return seen.filter((i) => !((painted[i] ?? 0) > 0));
            }, { message: `pages in view at ${top}px without ink` })
            .toEqual([]);
        expect((await withCanvas(page)).length).toBeLessThan(10);
    }
});

test('what changed on a page without a canvas is there when it comes back', async ({ page }) => {
    test.setTimeout(120_000);
    await openAtPage45(page);
    await page.keyboard.type('Here ');
    await settle(page);
    const before = (await ink(page))[44]!;

    await page.keyboard.press('Control+Home');
    await settle(page);
    await expect.poll(() => withCanvas(page)).not.toContain(44);
    /* Undo goes back to page 45, which the view then shows again. */
    await page.keyboard.press('Control+z');
    await expect.poll(() => withCanvas(page)).toContain(44);
    await expect.poll(async () => (await ink(page))[44] ?? 0).toBeGreaterThan(0);
    expect((await ink(page))[44]).not.toBe(before);
    expect(await documentText(page)).not.toContain('Here ');
});

test('a drag keeps the page it began on', async ({ page }) => {
    test.setTimeout(120_000);
    await openAtPage45(page);
    const card = cards(page).nth(44);
    const box = (await card.boundingBox())!;
    const from = { x: box.x + box.width / 2, y: box.y + 160 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await card.locator('canvas.editor-canvas').evaluate((c) => {
        (c as any).__same = true;
    });
    const here = await page.evaluate(() => document.querySelector('.editor-viewport')!.scrollTop);
    await page.evaluate((top) => {
        document.querySelector('.editor-viewport')!.scrollTop = top;
    }, here - 9_000);
    await page.mouse.move(from.x, from.y + 20, { steps: 4 });
    await settle(page);
    const same = () =>
        card.evaluate((c) => (c.querySelector('canvas.editor-canvas') as any)?.__same === true);
    expect(await same(), 'the canvas that holds the pointer').toBe(true);
    await page.mouse.up();
    await expect.poll(() => withCanvas(page)).not.toContain(44);

    const text = await page.evaluate(async () => {
        const clip = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return clip.plain as string;
    });
    expect(text.length, 'the text between the two pages').toBeGreaterThan(3_000);
});
