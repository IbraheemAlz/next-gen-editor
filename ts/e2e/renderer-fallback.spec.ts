import { test, expect, type Page } from '@playwright/test';

/* Issue #99 — a trap caused by the Vello path must not crash-loop.
   Recovery re-probes the GPU (#66), which would pick Vello again and trap
   again. After VELLO_TRAP_LIMIT (2) consecutive traps on Vello the client
   boots the next generation on Canvas2D without probing, and the engine
   reports the downgrade on `Event::Recovered.renderer_downgrade`.

   CI has no WebGPU, so `?mockBackend=vello` (a DEV-only hook the worker
   honours only in a dev build) makes each generation REPORT Vello while it
   actually paints with Canvas2D — enough to drive the client policy. */

async function trapAndAwaitRecovery(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const w = window as any;
        const before = w.__recoveredEvents.length;
        w.__paintIdle = false;
        await w.__engineClient.armTrap(1);
        await w.__dispatch({ type: 'PING' }).catch(() => undefined);
        for (let i = 0; i < 600; i++) {
            if (w.__recoveredEvents.length > before && w.__paintIdle === true) return;
            await new Promise((r) => setTimeout(r, 50));
        }
        throw new Error('recovery did not complete');
    });
}

test('two traps on Vello force the third generation onto Canvas2D, which stays up', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await page.goto('/?mockBackend=vello');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    await page.evaluate(() => {
        const w = window as any;
        w.__recoveredEvents = [];
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'RECOVERED') w.__recoveredEvents.push(e);
        });
    });
    expect(await page.evaluate(() => (window as any).__renderer)).toBe('vello');

    /* Trap 1 on Vello: below the limit — recovery re-probes, lands on
       Vello again, no downgrade. */
    await trapAndAwaitRecovery(page);
    let evts = await page.evaluate(() => (window as any).__recoveredEvents);
    expect(evts[0].renderer).toBe('vello');
    expect(evts[0].renderer_downgrade).toBeUndefined();
    /* Issue #315 — nothing lost, nothing changed: no banner. */
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);

    /* Trap 2 on Vello: the crash loop trips — generation 3 is forced. */
    await trapAndAwaitRecovery(page);
    evts = await page.evaluate(() => (window as any).__recoveredEvents);
    expect(evts).toHaveLength(2);
    expect(evts[1].renderer).toBe('canvas2d');
    expect(evts[1].renderer_downgrade).toEqual({
        from: 'vello',
        to: 'canvas2d',
        reason: 'CRASH_LOOP',
        consecutive_traps: 2,
    });

    const status = await page.evaluate(() => {
        const w = window as any;
        return {
            generation: w.__engineClient.generation,
            clientRenderer: w.__engineClient.renderer,
            windowRenderer: w.__renderer,
            downgrade: w.__engineClient.rendererDowngrade,
            lastRecovery: w.__engineClient.lastRecovery,
        };
    });
    expect(status.generation).toBe(3);
    expect(status.clientRenderer).toBe('canvas2d');
    expect(status.windowRenderer).toBe('canvas2d');
    expect(status.downgrade?.consecutive_traps).toBe(2);
    expect(status.lastRecovery?.rendererDowngrade?.reason).toBe('CRASH_LOOP');
    /* Issue #315 — the recovery that tripped the crash loop says so. */
    expect(status.lastRecovery?.rendererDowngraded).toBe(true);
    const banner = page.locator('.nge-recovery-banner');
    await expect(banner).toBeVisible();
    await expect(banner).toHaveAttribute('data-kinds', 'renderer-downgrade');
    await expect(banner).toContainText('The vello renderer failed 2 times in a row');
    await expect(banner).toContainText('Your document is intact');

    /* Generation 3 stays up: it answers, edits land, and no further
       recovery happens. */
    const alive = await page.evaluate(async () => {
        const w = window as any;
        const pong = await w.__dispatch({ type: 'PING' });
        const ins = await w.__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'ok' });
        /* Alive after the edit and its paint, too. */
        await w.__dispatch({ type: 'PING' });
        return { pong: pong.type, ins: ins.type, recoveries: w.__recoveredEvents.length };
    });
    expect(alive.pong).toBe('PONG');
    expect(alive.ins).not.toBe('ERROR');
    expect(alive.recoveries).toBe(2);
    expect(await page.evaluate(() => (window as any).__engineClient.generation)).toBe(3);

    /* The Dev HUD says why the session is on Canvas2D. */
    await page.evaluate(() => window.dispatchEvent(new Event('nge-toggle-hud')));
    const hud = page.locator('.nge-hud');
    await expect(hud).toContainText('Fallback');
    await expect(hud.locator('.nge-hud__warn')).toHaveText('vello → canvas2d (2 failures)');
});

test('without the mock, a production-shaped session never reports a downgrade', async ({
    page,
}) => {
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    const r = await page.evaluate(() => ({
        renderer: (window as any).__renderer,
        downgrade: (window as any).__engineClient.rendererDowngrade,
    }));
    expect(['vello', 'canvas2d']).toContain(r.renderer);
    expect(r.downgrade).toBeUndefined();
});

/* ------------------------------------------------------------------
   Issue #240 — the crash-loop streak persists across reloads (event-log
   `meta` row `renderer-streak`, 24 h decay).
   ------------------------------------------------------------------ */

type Streak = { renderer: string; count: number; at: number; live: boolean };

const readStreak = (page: Page): Promise<Streak | undefined> =>
    page.evaluate(
        () =>
            new Promise<Streak | undefined>((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction('meta', 'readonly');
                    const req = tx.objectStore('meta').get('renderer-streak');
                    tx.oncomplete = () => {
                        db.close();
                        const row = req.result;
                        resolve(
                            row
                                ? { renderer: row.renderer, count: row.count, at: row.at, live: row.live }
                                : undefined,
                        );
                    };
                    tx.onerror = () => reject(tx.error);
                };
                open.onerror = () => reject(open.error);
            }),
    );

/**
 * Plant a persisted streak the way a previous page lifetime would have
 * left it. The app boots once to create the event-log schema; the row is
 * then written from the `?test=` harness page, which runs no
 * EngineClient — so no `pagehide` bookkeeping of a live app can
 * overwrite it before the next boot reads it.
 */
async function plantStreak(page: Page, streak: Streak): Promise<void> {
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    await page.goto('/?test=a4-justified-mixed');
    await page.evaluate(
        (row: Streak) =>
            new Promise<void>((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction('meta', 'readwrite');
                    tx.objectStore('meta').put({ id: 'renderer-streak', ...row });
                    tx.oncomplete = () => {
                        db.close();
                        resolve();
                    };
                    tx.onerror = () => reject(tx.error);
                };
                open.onerror = () => reject(open.error);
            }),
        streak,
    );
}

async function bootMocked(page: Page): Promise<{
    renderer: string;
    probed: boolean;
    downgrade: any;
    generation: number;
}> {
    await page.goto('/?mockBackend=vello');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    return page.evaluate(() => {
        const w = window as any;
        return {
            renderer: w.__renderer,
            probed: w.__engineClient.rendererProbed,
            downgrade: w.__engineClient.rendererDowngrade,
            generation: w.__engineClient.generation,
        };
    });
}

test('a persisted crash loop boots Canvas2D without probing; the HUD retry re-probes', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await plantStreak(page, { renderer: 'vello', count: 2, at: Date.now() - 60_000, live: false });

    /* The mock would REPORT Vello if the worker probed at all — Canvas2D
       proves the probe was skipped. */
    const boot = await bootMocked(page);
    expect(boot.generation).toBe(1);
    expect(boot.renderer).toBe('canvas2d');
    expect(boot.probed).toBe(false);
    expect(boot.downgrade).toEqual({
        from: 'vello',
        to: 'canvas2d',
        reason: 'CRASH_LOOP',
        consecutive_traps: 2,
    });

    /* Sticky downgrade in the Dev HUD, with the retry action. */
    await page.evaluate(() => window.dispatchEvent(new Event('nge-toggle-hud')));
    const hud = page.locator('.nge-hud');
    await expect(hud.locator('.nge-hud__warn')).toHaveText('vello → canvas2d (2 failures)');
    const retry = hud.locator('.nge-hud__retry');
    await expect(retry).toHaveText('Retry vello');

    /* Retry: the record is forgotten and the engine probes again — in
       place (issue #270): a respawned generation, not a reload. */
    await retry.click();
    await page.waitForFunction(
        () => {
            const w = window as any;
            return w.__engineClient.generation === 2 && w.__recovered === true;
        },
        undefined,
        { timeout: 15_000 },
    );
    const after = await page.evaluate(() => {
        const w = window as any;
        return {
            renderer: w.__renderer,
            probed: w.__engineClient.rendererProbed,
            downgrade: w.__engineClient.rendererDowngrade,
        };
    });
    expect(after).toEqual({ renderer: 'vello', probed: true, downgrade: undefined });
    await expect(page.locator('.nge-hud__warn')).toHaveCount(0);
    /* The fresh Vello generation is marked live (count reset). */
    await expect.poll(() => readStreak(page)).toMatchObject({ count: 0, live: true });
});

/* Issue #270 — "Retry vello" used to reload the page: a new session, whose
   boot clears the event log, so an unsaved document was lost. The retry
   now restarts the engine IN PLACE as a recovery generation without a
   trap: the typed text, the zoom and the page lifetime itself survive. */
test('Retry vello keeps the document and the zoom — no reload (#270)', async ({ page }) => {
    test.setTimeout(90_000);
    await plantStreak(page, { renderer: 'vello', count: 2, at: Date.now() - 60_000, live: false });
    const boot = await bootMocked(page);
    expect(boot.renderer).toBe('canvas2d');
    expect(boot.downgrade?.consecutive_traps).toBe(2);

    /* Only this page lifetime carries the marker: a reload drops it. */
    await page.evaluate(() => {
        (window as any).__sameLifetime = true;
    });
    const docText = (): Promise<string> =>
        page.evaluate(async () => {
            const dispatch = (window as any).__dispatch;
            await dispatch({ type: 'SELECT_ALL' });
            const p = await dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
            return p.type === 'CLIPBOARD_PAYLOAD' ? p.plain : `<${p.type}>`;
        });
    const pageHeight = (): Promise<number> =>
        page.evaluate(async () => {
            const evt = await (window as any).__dispatch({
                type: 'REQUEST_PAINT',
                viewport: { x: 0, y: 0, w: 0, h: 0 },
                dirty: undefined,
            });
            return evt.type === 'PAINTED' ? (evt.page_heights[0] ?? -1) : -1;
        });
    const zoomValues = (): Promise<string[]> =>
        page.$$eval('.nge-zoom__select', (els) =>
            els.map((el) => (el as HTMLSelectElement).value),
        );

    /* Type through the real input path, then zoom to 150 %. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('Keep me ');
    await expect.poll(docText).toContain('Keep me ');
    const h100 = await pageHeight();
    await page.locator('.nge-zoom__select').first().selectOption('1.5');
    await expect.poll(zoomValues).toEqual(['1.5']);
    const h150 = await pageHeight();
    expect(h150 / h100).toBeCloseTo(1.5, 3);
    const before = await docText();

    /* Retry from the Dev HUD. */
    await page.evaluate(() => window.dispatchEvent(new Event('nge-toggle-hud')));
    await page.locator('.nge-hud__retry').click();
    await page.waitForFunction(
        () => {
            const w = window as any;
            return w.__engineClient.generation === 2 && w.__recovered === true;
        },
        undefined,
        { timeout: 15_000 },
    );
    const after = await page.evaluate(() => {
        const w = window as any;
        const info = w.__engineClient.lastRecovery;
        return {
            sameLifetime: w.__sameLifetime === true,
            renderer: w.__renderer,
            downgrade: w.__engineClient.rendererDowngrade,
            cause: info?.cause,
            restored: info?.restored,
            appliedCommands: info?.appliedCommands,
        };
    });
    expect(after.sameLifetime, 'no page reload').toBe(true);
    expect(after.renderer).toBe('vello');
    expect(after.downgrade).toBeUndefined();
    expect(after.cause).toBe('renderer-retry');
    /* The retired worker snapshotted the log head: nothing of the document is
       left to replay. The notice over the page goes with the retry, and where the
       page looks is sent a frame after the zoom (`SET_VIEWPORT`, `EXPAND_LAYOUT`):
       that may come behind the snapshot, and the next engine gets it (#98). */
    expect(after.restored).toBe(true);
    expect(after.appliedCommands).toBeLessThanOrEqual(2);

    /* The document and the zoom survived. */
    expect(await docText()).toBe(before);
    await expect.poll(zoomValues).toEqual(['1.5']);
    expect(await pageHeight()).toBeCloseTo(h150, 3);

    /* A planned respawn is not a crash: no trap overlay, no loss banner;
       the HUD's recovery row names the retry, and the fallback row is gone. */
    await expect(page.locator('.nge-trap')).toHaveCount(0);
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
    await expect(page.locator('.nge-hud__recovery-base')).toContainText('renderer retry');
    await expect(page.locator('.nge-hud__warn')).toHaveCount(0);

    /* The retried engine keeps editing the same document. */
    await page.evaluate(async () => {
        const pos = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
        await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: pos, end: pos },
            caret: pos,
        });
    });
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('Still ');
    await expect.poll(docText).toBe(`Still ${before}`);
});

test('a Vello generation that died with its tab counts toward the limit', async ({ page }) => {
    test.setTimeout(90_000);
    /* One earlier failure, and the generation after it still `live`: it
       never proved stable and never shut down cleanly. */
    await plantStreak(page, { renderer: 'vello', count: 1, at: Date.now() - 5_000, live: true });
    const boot = await bootMocked(page);
    expect(boot.renderer).toBe('canvas2d');
    expect(boot.probed).toBe(false);
    expect(boot.downgrade?.consecutive_traps).toBe(2);
    /* The death is folded into the record, so later boots do not count
       it again. */
    await expect.poll(() => readStreak(page)).toMatchObject({ count: 2, live: false });
});

test('a persisted streak older than 24 h is ignored', async ({ page }) => {
    test.setTimeout(90_000);
    await plantStreak(page, {
        renderer: 'vello',
        count: 5,
        at: Date.now() - 25 * 60 * 60 * 1000,
        live: false,
    });
    const boot = await bootMocked(page);
    expect(boot.renderer).toBe('vello');
    expect(boot.probed).toBe(true);
    expect(boot.downgrade).toBeUndefined();
    await expect.poll(() => readStreak(page)).toMatchObject({ count: 0, live: true });
});

test('a trap loop that spans a reload still trips the limit', async ({ page }) => {
    test.setTimeout(90_000);
    await page.goto('/?mockBackend=vello');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    await page.evaluate(() => {
        const w = window as any;
        w.__recoveredEvents = [];
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'RECOVERED') w.__recoveredEvents.push(e);
        });
    });
    /* Trap 1 — below the limit, recovery stays on Vello. */
    await trapAndAwaitRecovery(page);
    await expect.poll(() => readStreak(page)).toMatchObject({ count: 1, live: true });

    /* Reload: a fresh EngineClient resumes the count (a clean pagehide
       is not a failure)… */
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    expect(await page.evaluate(() => (window as any).__renderer)).toBe('vello');
    await page.evaluate(() => {
        const w = window as any;
        w.__recoveredEvents = [];
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'RECOVERED') w.__recoveredEvents.push(e);
        });
    });
    /* …so trap 2 trips it: the recovered generation is forced. */
    await trapAndAwaitRecovery(page);
    const evts = await page.evaluate(() => (window as any).__recoveredEvents);
    expect(evts[0].renderer).toBe('canvas2d');
    expect(evts[0].renderer_downgrade?.consecutive_traps).toBe(2);
});
