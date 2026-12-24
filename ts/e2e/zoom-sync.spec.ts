import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';

/* Issue #52 — what shows the zoom mirrors the ENGINE's
   (`SELECTION_CHANGED.zoom`), never a signal of its own: the control in the
   status bar and View > Zoom. A change through either — mouse, keyboard, the
   +/- buttons — or a raw `SET_ZOOM` from outside the UI shows in both. */

const zoomValues = (page: Page): Promise<string[]> =>
    page.$$eval('.nge-zoom__select', (els) =>
        els.map((el) => (el as HTMLSelectElement).value),
    );

async function expectZoom(page: Page, value: string): Promise<void> {
    await expect.poll(() => zoomValues(page)).toEqual([value]);
}

test('the status bar and the View tab show the engine zoom, whichever changed it (#232)', async ({
    page,
}) => {
    await boot(page);
    const select = page.locator('.nge-zoom__select');
    await expect(select, 'one zoom control in the status bar').toHaveCount(1);
    await expectZoom(page, '1');

    /* View > Zoom: a preset, and the tick is on what the zoom is now. */
    const checked = async (): Promise<string[]> => {
        const open = await ribbonTool(page, 'View', 'Zoom');
        await open.click();
        const names = await page
            .getByRole('menu', { name: 'Zoom' })
            .locator('[aria-checked="true"]')
            .allInnerTexts();
        await page.keyboard.press('Escape');
        return names.map((n) => n.trim());
    };
    await (await ribbonTool(page, 'View', 'Zoom')).click();
    await page.getByRole('menuitemradio', { name: '125%' }).click();
    await expectZoom(page, '1.25');

    /* The keyboard on the status bar's (focus + ArrowDown = next preset). */
    await select.focus();
    await page.keyboard.press('ArrowDown');
    await expectZoom(page, '1.5');
    expect(await checked()).toEqual(['150%']);

    /* The step buttons land off-preset; its value is shown all the same. */
    await page.locator('.nge-zoom').getByRole('button', { name: 'Zoom in' }).click();
    await expectZoom(page, '1.6');
    await expect(select.locator('option:checked')).toHaveText('160%');
    expect(await checked()).toEqual([]);

    /* A zoom the UI never issued (raw dispatch) is shown too - the engine,
       not the control, is the source of truth. */
    await page.evaluate(() => (window as any).__dispatch({ type: 'SET_ZOOM', scale: 0.75 }));
    await expectZoom(page, '0.75');

    /* Out-of-range requests show the engine's CLAMPED value. */
    await page.evaluate(() => (window as any).__dispatch({ type: 'SET_ZOOM', scale: 9 }));
    await expectZoom(page, '4');

    await (await ribbonTool(page, 'View', '100%')).click();
    await expectZoom(page, '1');
});

/* The engine answers a zoom once the pages are laid out at it, and the clicks
   that came before that answer all asked for the same one. */
test('every click on + and - is a step, however quickly they come (#1366)', async ({ page }) => {
    await boot(page);
    const click = (name: string, times: number): Promise<void> =>
        page
            .locator('.nge-zoom')
            .getByRole('button', { name })
            .evaluate((button, n) => {
                for (let i = 0; i < n; i++) (button as HTMLButtonElement).click();
            }, times);
    await click('Zoom in', 8);
    await expectZoom(page, '1.8');
    await click('Zoom out', 3);
    await expectZoom(page, '1.5');
});

/* Issue #231 — `SET_ZOOM` / `SET_DEVICE_SCALE` repaint (a fresh
   `page_tops` / `page_heights` / `document_height`) without mutating
   the document, so the worker's `document_mutation_seq` gate never fired
   a `PAINTED` broadcast for them: the overlays + page geometry stayed at
   their PRE-zoom values until the user typed a character. Both checks
   below run with ZERO edits in between the `SET_ZOOM` and the assertion —
   that's the bug: everything must already be correct. */
test('zoom rescales page geometry and the caret overlay before any edit', async ({ page }) => {
    await boot(page);

    /* Caret overlay height at 100 % — a real DOM element positioned in
       absolute CSS px (`CaretOverlay.tsx`) — since #280 the page card
       grows with the zoom too (see the #280 DOM-size tests below). */
    const caret = page.locator('.editor-page[data-page-index="0"] .caret');
    const before = await caret.evaluate((el) => el.getBoundingClientRect().height);
    expect(before).toBeGreaterThan(0);

    /* Install a listener BEFORE dispatching so no broadcast is missed,
       then poll its most recent reading — robust against any number of
       intervening `PAINTED`s (e.g. a stray scroll-driven `EXPAND_LAYOUT`)
       since we only care that the LATEST one already reflects 150 %. */
    await page.evaluate(() => {
        (window as any).__lastPageHeight = undefined;
        (window as any).__engineClient.subscribe((evt: any) => {
            if (evt.type === 'PAINTED' && evt.page_heights.length > 0) {
                (window as any).__lastPageHeight = evt.page_heights[0];
            }
        });
    });
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    /* `PAGE_H_PT` / `SCREEN_DPI_SCALE` mirror `ts/src/state/engine-store.ts` —
       A4 height in layout pt × the print-to-screen DPI factor. */
    const PAGE_H_PT = 841.9;
    const SCREEN_DPI_SCALE = 4 / 3;
    const expectedPageHeightAt150 = PAGE_H_PT * dpr * SCREEN_DPI_SCALE * 1.5;

    await page.evaluate(() => (window as any).__dispatch({ type: 'SET_ZOOM', scale: 1.5 }));

    /* Page geometry: the broadcast PAINTED already carries the 150 %
       height — no edit dispatched anywhere above. */
    await expect
        .poll(() => page.evaluate(() => (window as any).__lastPageHeight))
        .toBeGreaterThan(expectedPageHeightAt150 * 0.99);

    /* Overlay rect: the caret grew proportionally with the new scale. */
    await expect
        .poll(() => caret.evaluate((el) => el.getBoundingClientRect().height))
        .toBeGreaterThan(before * 1.49);
});

/* ——— Issue #280 — zoom VISIBLY resizes the page ———
   The page card used to be a fixed 794 × 1123 CSS box; `SET_ZOOM` only
   densified the backing store inside it. Every card is now sized from the
   engine's reported page geometry, so the assertions below are on DOM
   sizes (headless Chrome never composites the transferred canvas — a
   screenshot would be blank; the DOM box is the truth the user sees). */

interface Box {
    x: number;
    y: number;
    w: number;
    h: number;
}

const boxOf = (page: Page, selector: string): Promise<Box | null> =>
    page.evaluate((sel) => {
        const el = document.querySelector(sel);
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return { x: r.left, y: r.top, w: r.width, h: r.height };
    }, selector);

const PAGE0 = '.editor-page[data-page-index="0"]';

async function setZoom(page: Page, z: number): Promise<void> {
    await page.evaluate((scale) => (window as any).__dispatch({ type: 'SET_ZOOM', scale }), z);
    await expectZoom(page, String(z));
}

/** Poll until page 0's card is `factor ×` the 100 % box (±1.5 CSS px —
 *  the card is the ceil'd device bitmap ÷ the device-px ratio). */
async function expectCardScaled(page: Page, base: Box, factor: number): Promise<Box> {
    await expect
        .poll(
            async () => {
                const b = await boxOf(page, PAGE0);
                return (
                    b !== null &&
                    Math.abs(b.w - base.w * factor) <= 1.5 &&
                    Math.abs(b.h - base.h * factor) <= 1.5
                );
            },
            { message: `page card at ${factor * 100} %` },
        )
        .toBe(true);
    return (await boxOf(page, PAGE0))!;
}

test('zoom resizes the page card, the canvas, the scroll range and the overlays (DOM size)', async ({
    page,
}) => {
    await boot(page);
    /* Select the seed text so the selection overlay has rects to measure;
       the caret sits at the selection's end. */
    await page.evaluate(() => (window as any).__dispatch({ type: 'SELECT_ALL' }));
    await expect(page.locator(`${PAGE0} .selection-rect`).first()).toBeAttached();

    const measure = async () => {
        const card = (await boxOf(page, PAGE0))!;
        const canvas = (await boxOf(page, `${PAGE0} canvas`))!;
        const caret = (await boxOf(page, `${PAGE0} .caret`))!;
        const sel = (await boxOf(page, `${PAGE0} .selection-rect`))!;
        const scrollH = await page.evaluate(
            () => document.querySelector('.editor-viewport')!.scrollHeight,
        );
        const strip = await boxOf(page, '.nge-ruler__strip');
        return {
            card,
            canvas,
            /* Overlays in PAGE-LOCAL CSS px — the space that must scale. */
            caret: { x: caret.x - card.x, y: caret.y - card.y, w: caret.w, h: caret.h },
            sel: { x: sel.x - card.x, y: sel.y - card.y, w: sel.w, h: sel.h },
            scrollH,
            strip,
        };
    };

    const base = await measure();
    /* 100 %: A4 at 96 DPI. */
    expect(Math.abs(base.card.w - 794)).toBeLessThanOrEqual(1);
    expect(Math.abs(base.card.h - 1123)).toBeLessThanOrEqual(1);

    for (const factor of [1.5, 0.75]) {
        await setZoom(page, factor);
        const card = await expectCardScaled(page, base.card, factor);
        /* The overlays follow the page geometry — poll: the SELECTION_CHANGED
           reply and the PAINTED broadcast land a task apart. */
        await expect
            .poll(
                async () => {
                    const m = await measure();
                    const near = (a: number, b: number, tol: number) => Math.abs(a - b) <= tol;
                    return {
                        canvasFillsCard:
                            near(m.canvas.w, card.w, 0.5) && near(m.canvas.h, card.h, 0.5),
                        caretX: near(m.caret.x, base.caret.x * factor, 2),
                        caretY: near(m.caret.y, base.caret.y * factor, 2),
                        caretH: near(m.caret.h, base.caret.h * factor, 1),
                        selX: near(m.sel.x, base.sel.x * factor, 2),
                        selY: near(m.sel.y, base.sel.y * factor, 2),
                        selW: near(m.sel.w, base.sel.w * factor, 2),
                        selH: near(m.sel.h, base.sel.h * factor, 1),
                        /* The ruler strip spans exactly the zoomed page,
                           pinned to its left edge. */
                        ruler:
                            m.strip === null ||
                            (near(m.strip.w, card.w, 1.5) && near(m.strip.x, card.x, 1.5)),
                    };
                },
                { message: `overlays at ${factor * 100} %` },
            )
            .toEqual({
                canvasFillsCard: true,
                caretX: true,
                caretY: true,
                caretH: true,
                selX: true,
                selY: true,
                selW: true,
                selH: true,
                ruler: true,
            });
        /* The scroll container grows / shrinks with the page. */
        const scrollH = (await measure()).scrollH;
        if (factor > 1) expect(scrollH).toBeGreaterThan(base.scrollH * 1.3);
        else expect(scrollH).toBeLessThanOrEqual(base.scrollH);
    }
});

test('every page card and the inter-page gap scale with zoom (multi-page)', async ({ page }) => {
    await boot(page);
    const lines = Array.from(
        { length: 60 },
        (_, i) => `Line ${i + 1}: the quick brown fox jumps over the lazy dog.`,
    ).join('\n');
    await page.evaluate((text) => (window as any).__dispatch({ type: 'PASTE_PLAIN', text }), lines);
    await expect
        .poll(() => page.locator('.editor-page').count(), { timeout: 10_000 })
        .toBeGreaterThanOrEqual(2);

    const pages = () =>
        page.$$eval('.editor-page', (els) =>
            els.slice(0, 2).map((el) => {
                const r = el.getBoundingClientRect();
                return { top: r.top, bottom: r.bottom, w: r.width, h: r.height };
            }),
        );
    const [p0, p1] = await pages();
    expect(Math.abs(p1!.top - p0!.bottom - 64)).toBeLessThanOrEqual(1);

    await setZoom(page, 1.5);
    await expect
        .poll(async () => {
            const [a, b] = await pages();
            return (
                Math.abs(b!.w - p1!.w * 1.5) <= 1.5 &&
                Math.abs(b!.h - p1!.h * 1.5) <= 1.5 &&
                Math.abs(b!.top - a!.bottom - 96) <= 1
            );
        })
        .toBe(true);

    /* Past the backing-store cap (4 device px per pt): 400 % on a DPR-1
       display paints at the capped density, but the CARD is still exactly
       4 × — the shell mirrors the engine's cap when converting geometry. */
    await setZoom(page, 4);
    await expect
        .poll(async () => {
            const [a] = await pages();
            return Math.abs(a!.w - p0!.w * 4) <= 2 && Math.abs(a!.h - p0!.h * 4) <= 2;
        })
        .toBe(true);
});

test('crash recovery at 150 % keeps the zoomed page size on fresh canvases', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    const base = (await boxOf(page, PAGE0))!;
    await setZoom(page, 1.5);
    const zoomed = await expectCardScaled(page, base, 1.5);
    await page.evaluate(() => {
        (window as any).__preCanvas = document.querySelector('.editor-page canvas');
    });

    await page.evaluate(async () => {
        const client = (window as any).__engineClient;
        await client.armTrap(1);
        await (window as any).__dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600 && (window as any).__recovered !== true; i++) {
            await new Promise((r) => setTimeout(r, 50));
        }
    });
    expect(await page.evaluate(() => (window as any).__recovered)).toBe(true);
    await expectZoom(page, '1.5');

    /* A fresh <canvas> (never re-transferred), filling a card that kept
       its 150 % size. */
    expect(
        await page.evaluate(
            () => document.querySelector('.editor-page canvas') !== (window as any).__preCanvas,
        ),
    ).toBe(true);
    await expect
        .poll(async () => {
            const card = (await boxOf(page, PAGE0))!;
            const canvas = (await boxOf(page, `${PAGE0} canvas`))!;
            return (
                Math.abs(card.w - zoomed.w) <= 0.5 &&
                Math.abs(card.h - zoomed.h) <= 0.5 &&
                Math.abs(canvas.w - card.w) <= 0.5 &&
                Math.abs(canvas.h - card.h) <= 0.5
            );
        })
        .toBe(true);
});

test('Fit width fills the viewport, follows resizes, and yields to any other zoom', async ({
    page,
}) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await boot(page);
    /* The D2.5 EngineStats debug strip overlays the footer's right edge. */
    await page.evaluate(() => document.getElementById('stats')?.remove());
    const fit = page.locator('.nge-zoom').first().getByRole('button', { name: 'Fit page width' });

    const expected = () =>
        page.evaluate(() => {
            const v = document.querySelector<HTMLElement>('.editor-viewport')!;
            const cs = getComputedStyle(v);
            const avail =
                v.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
            return { avail, zoom: Math.floor((avail / ((595.3 * 96) / 72)) * 100) / 100 };
        });
    /* The page card fills the viewport's content width (within the 1 %
       zoom quantum) without overflowing it, and the controls show the
       computed zoom. */
    const cardFits = async (): Promise<boolean> => {
        const { avail, zoom } = await expected();
        const card = await boxOf(page, PAGE0);
        const shown = Number((await zoomValues(page))[0]);
        return (
            card !== null &&
            /* One 1 % quantum of slack: the widget measures the laid-out
               card (a whole device px wide) rather than the 793.73 px A4. */
            Math.abs(shown - Math.max(0.25, Math.min(4, zoom))) <= 0.0101 &&
            card.w <= avail + 0.5 &&
            card.w >= avail - 0.02 * card.w - 1
        );
    };

    await fit.click();
    await expect(fit).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(cardFits).toBe(true);

    /* The mode is sticky: a narrower window re-fits. */
    const before = Number((await zoomValues(page))[0]);
    await page.setViewportSize({ width: 1000, height: 900 });
    await expect.poll(async () => Number((await zoomValues(page))[0])).toBeLessThan(before);
    await expect.poll(cardFits).toBe(true);

    /* Any other zoom leaves the mode. */
    await page.locator('.nge-zoom__select').first().selectOption('1');
    await expect(fit).toHaveAttribute('aria-pressed', 'false');
    await page.setViewportSize({ width: 1300, height: 900 });
    /* A re-fit would run in the ResizeObserver callback of the first frame
       after the resize and dispatch SET_ZOOM (issue #699: this was a fixed
       300 ms sleep, vacuous on a loaded runner). Wait for that frame, then
       for a worker round trip queued behind any such dispatch, THEN assert
       the zoom did not move. */
    await page.evaluate(
        () =>
            new Promise<void>((resolve) =>
                requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
            ),
    );
    await settle(page);
    expect(await zoomValues(page)).toEqual(['1']);
});

/* Issue #737 — the Fit-width mode used to derive the page's 100 % width as
   `page card width ÷ zoom signal`. The zoom signal follows the zoom's
   `SELECTION_CHANGED` reply and the card follows the repaint's `PAINTED`: two
   events in different tasks, so a refit between them divided a 100 %-wide card
   by a 128 % zoom and latched 162 % (page card 1286 px instead of 1016 px, for
   good: the in-flight guard swallowed the corrective ask and nothing else
   re-measured). A loaded machine stretches the window until the failure was
   3 runs in 5; this spec makes the window as wide as we like by HOLDING the
   zoom's `PAINTED` broadcast: the zoom reply lands, the card stays at 100 %,
   and a refit is forced inside that gap by a 1 px viewport resize. */

/** Delay the repaint of a zoom: from the `SELECTION_CHANGED` reply that
 *  carries a zoom other than 100 % on, every `PAINTED` the shell's
 *  subscribers would see is parked until `window.__releasePainted()` - the
 *  zoom signal has moved, the page cards have not. Everything before that
 *  reply (a `PAINTED` of the 100 % layout that is still in flight) is
 *  delivered in order, as the real worker queue does: a held event is only
 *  ever one the engine emitted AFTER the zoom reply. Wraps the subscribers
 *  the client already has, so it must run after boot. */
async function holdZoomRepaint(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        const subs: Set<(e: any) => void> = w.__engineClient.subscribers;
        const held: Array<() => void> = [];
        let armed = false;
        let holding = true;
        for (const fn of [...subs]) {
            subs.delete(fn);
            subs.add((e: any) => {
                if (e.type === 'SELECTION_CHANGED' && Math.abs((e.zoom ?? 1) - 1) > 0.01) armed = true;
                if (holding && armed && e.type === 'PAINTED') held.push(() => fn(e));
                else fn(e);
            });
        }
        w.__heldPainted = () => held.length;
        w.__releasePainted = () => {
            holding = false;
            for (const replay of held.splice(0)) replay();
        };
    });
}

test('Fit width does not trust a page card that lags the zoom (#737)', async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await boot(page);
    await page.evaluate(() => document.getElementById('stats')?.remove());
    const fit = page.locator('.nge-zoom').first().getByRole('button', { name: 'Fit page width' });
    const A4_CSS = (595.3 * 96) / 72;

    const viewportAvail = () =>
        page.evaluate(() => {
            const v = document.querySelector<HTMLElement>('.editor-viewport')!;
            const cs = getComputedStyle(v);
            return v.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
        });
    const shownZoom = async () => Number((await zoomValues(page))[0]);
    const fitZoom = async () => Math.floor(((await viewportAvail()) / A4_CSS) * 100) / 100;

    await holdZoomRepaint(page);
    await fit.click();
    await expect(fit).toHaveAttribute('aria-pressed', 'true');

    /* The zoom reply lands; its repaint is held, so the card is still the
       100 % one. This is the moment the old refit measured. */
    const zoomVsFit = async (): Promise<string> => {
        const shown = await shownZoom();
        const wanted = await fitZoom();
        return Math.abs(shown - wanted) <= 0.0101 ? 'fitted' : `zoom ${shown}, fit is ${wanted}`;
    };
    await expect.poll(zoomVsFit).toBe('fitted');
    const staleCard = (await boxOf(page, PAGE0))!;
    expect(Math.abs(staleCard.w - 794)).toBeLessThanOrEqual(1.5);
    expect(await page.evaluate(() => (window as any).__heldPainted())).toBeGreaterThan(0);
    const landed = await shownZoom();

    /* Force a refit inside the gap: a 1 px wider window. Old code: card 794 ÷
       zoom 1.28 -> a 100 % page "625 px wide" -> asks ~1.62. */
    await page.setViewportSize({ width: 1401, height: 900 });
    await page.evaluate(
        () => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
    );
    /* Round-trip the worker: anything the refit asked for is applied behind
       this (one FIFO queue). */
    await page.evaluate(() => (window as any).__dispatch({ type: 'PING' }));
    expect(await zoomVsFit()).toBe('fitted');
    expect(await shownZoom()).toBe(landed);

    /* The repaints arrive; the card catches up to the fitted zoom, and the
       mode stays on and stays put. */
    await page.evaluate(() => (window as any).__releasePainted());
    await expect
        .poll(async () => {
            const avail = await viewportAvail();
            const card = await boxOf(page, PAGE0);
            const zoom = await shownZoom();
            return (
                card !== null &&
                Math.abs(zoom - (await fitZoom())) <= 0.0101 &&
                card.w <= avail + 0.5 &&
                card.w >= avail - 0.02 * card.w - 1
            );
        })
        .toBe(true);
    await expect(fit).toHaveAttribute('aria-pressed', 'true');
    expect(await shownZoom()).toBe(landed);
});

test('Fit width re-fits when the first page changes size, not only when the window does (#737)', async ({
    page,
}) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await boot(page);
    await page.evaluate(() => document.getElementById('stats')?.remove());
    const fit = page.locator('.nge-zoom').first().getByRole('button', { name: 'Fit page width' });
    const PORTRAIT_CSS = (595.3 * 96) / 72;
    const LANDSCAPE_CSS = (841.9 * 96) / 72;

    /** The card fills the viewport's content width and the controls show the
     *  zoom that page width fits at (within the 1 % quantum). */
    const cardFillsViewport = (pageCss: number) =>
        page.evaluate((pageCssPx) => {
            const v = document.querySelector<HTMLElement>('.editor-viewport')!;
            const cs = getComputedStyle(v);
            const avail = v.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
            const card = document.querySelector<HTMLElement>('.editor-page[data-page-index="0"]')!;
            const w = card.getBoundingClientRect().width;
            const shown = Number(
                (document.querySelector('.nge-zoom__select') as HTMLSelectElement).value,
            );
            const wanted = Math.floor((avail / pageCssPx) * 100) / 100;
            return Math.abs(shown - wanted) <= 0.0101 && w <= avail + 0.5 && w >= avail - 0.02 * w - 1;
        }, pageCss);

    await fit.click();
    await expect(fit).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(() => cardFillsViewport(PORTRAIT_CSS)).toBe(true);
    const portrait = Number((await zoomValues(page))[0]);
    expect(portrait).toBeGreaterThan(1.2);

    /* Page Setup -> Landscape -> Apply, through the real dialog. */
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await page.getByRole('radio', { name: 'Landscape' }).click();
    await page.getByRole('button', { name: 'Apply' }).click();

    /* The viewport did not change size: only the page did. */
    await expect.poll(() => cardFillsViewport(LANDSCAPE_CSS)).toBe(true);
    expect(Number((await zoomValues(page))[0])).toBeLessThan(portrait);
    await expect(fit).toHaveAttribute('aria-pressed', 'true');
});

/* Issue #280 — on a HiDPI display the backing-store cap bites earlier
   (DPR 2 × 4/3 × 2 = 5.33 > 4 device px per pt at 200 %): the engine
   paints at the capped density, and the card + overlays must still be
   exactly 2 × — the shell's device-px ratio mirrors the cap. */
test.describe('HiDPI', () => {
    test.use({ deviceScaleFactor: 2 });

    test('the paint-scale cap never changes the visible zoom', async ({ page }) => {
        await boot(page);
        expect(await page.evaluate(() => window.devicePixelRatio)).toBe(2);
        const base = (await boxOf(page, PAGE0))!;
        const caret0 = (await boxOf(page, `${PAGE0} .caret`))!;
        expect(Math.abs(base.w - 794)).toBeLessThanOrEqual(1);
        for (const factor of [1.5, 2]) {
            await setZoom(page, factor);
            await expectCardScaled(page, base, factor);
            await expect
                .poll(async () => (await boxOf(page, `${PAGE0} .caret`))!.h)
                .toBeCloseTo(caret0.h * factor, 0);
        }
    });
});
