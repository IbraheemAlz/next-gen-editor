import { test, expect, type Page } from '@playwright/test';
import { SINK_ORIGIN, telemetryBox, type Batch } from './helpers/telemetry';

/* Issue #86 — D5.7 real telemetry transport.
 *
 * Points the collector at `tools/telemetry-sink` (booted by
 * `playwright.config.ts`'s second `webServer` entry) via
 * `?telemetryEndpoint=`, then exercises the three acceptance items that
 * need a real browser + wasm build:
 *   - an opted-in session's flush reaches the sink,
 *   - a forced trap produces a CRASH sample that reaches the sink,
 *   - opting out sends nothing (a real network-request assertion, not just
 *     an empty receiver list).
 *
 * `window.__setTelemetryEnabled` / `window.__telemetryFlush` are debug + e2e
 * hooks (see `ts/src/index.tsx` / `ts/src/state/telemetry.ts`). */

/** Flattened `kind.type` tags across every event in every received batch —
 *  the shape the assertions below care about. */
const sampleTypes = (batches: Batch[]): string[] =>
    batches.flatMap((batch) => batch.events.map((event) => event.kind.type));

async function gotoOptedIn(page: Page, query: string): Promise<void> {
    await page.goto(`/${query}`);
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 15_000,
    });
    await page.evaluate(() => (window as any).__setTelemetryEnabled(true));
}

test.describe('D5.7 telemetry transport (Issue #86)', () => {
    test('an opted-in flush reaches the sink', async ({ page }) => {
        const { query, batches } = telemetryBox(page);
        await gotoOptedIn(page, query);

        // A real edit so ENGINE_STATS reflects a live document, then force
        // a flush instead of waiting on the 60 s interval.
        await page.evaluate(async () => {
            await (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'x' });
            await (window as any).__telemetryFlush();
        });

        await expect
            .poll(async () => sampleTypes(await batches()), { timeout: 10_000 })
            .toContain('ENGINE_STATS');
    });

    test('a forced trap produces a CRASH sample that reaches the sink', async ({ page }) => {
        const { query, batches } = telemetryBox(page);
        await gotoOptedIn(page, query);

        await page.evaluate(() => (window as any).__engineClient.forceTrap());
        // Recovery is best-effort context for the sample, not a precondition
        // for it existing — the PENDING sample fires synchronously with the
        // trap (see `armCrashSample` in telemetry.ts), well before recovery
        // finishes.
        await expect
            .poll(async () => sampleTypes(await batches()), { timeout: 10_000 })
            .toContain('CRASH');

        const outcomes = (await batches())
            .flatMap((b) => b.events)
            .filter((e) => e.kind.type === 'CRASH')
            .map((e) => e.kind.recovery_outcome);
        expect(outcomes.length).toBeGreaterThan(0);
        expect(outcomes.every((o) => o === 'PENDING' || o === 'RECOVERED' || o === 'FAILED')).toBe(true);

        /* Issue #315 — the RECOVERED follow-up carries the recovery's
           flags (booleans + counts only); the PENDING one keeps its exact
           #86 shape. */
        type CrashKind = { type: string; recovery_outcome?: string; recovery?: Record<string, unknown> };
        const crashKinds = async (): Promise<CrashKind[]> =>
            (await batches())
                .flatMap((b) => b.events)
                .map((e) => e.kind)
                .filter((k) => k.type === 'CRASH');
        await expect
            .poll(async () => (await crashKinds()).some((k) => k.recovery_outcome === 'RECOVERED'), {
                timeout: 15_000,
            })
            .toBe(true);
        const kinds = await crashKinds();
        const recovered = kinds.find((k) => k.recovery_outcome === 'RECOVERED')!;
        expect(Object.keys(recovered.recovery ?? {}).sort()).toEqual([
            'journal_gap',
            'log_truncated',
            'lost_commands',
            'package_fallbacks',
            'package_lost',
            'pinned_base',
            'replayed_commands',
            'snapshot_fallbacks',
            'snapshot_restored',
            'tail_dropped',
        ]);
        expect(recovered.recovery).toMatchObject({
            tail_dropped: false,
            package_lost: false,
            log_truncated: false,
        });
        for (const k of kinds.filter((x) => x.recovery_outcome === 'PENDING')) {
            expect(k.recovery).toBeUndefined();
        }
    });

    test('a batch flushes on visibilitychange, not just the 60s interval', async ({ page }) => {
        const { query, batches } = telemetryBox(page);
        await gotoOptedIn(page, query);

        // No manual __telemetryFlush() call here — the ONLY thing that
        // should trigger a flush is the simulated tab-hide below. `flush()`
        // always samples ENGINE_STATS, so its presence alone proves a
        // flush ran.
        await page.evaluate(() => {
            Object.defineProperty(document, 'visibilityState', {
                configurable: true,
                get: () => 'hidden',
            });
            document.dispatchEvent(new Event('visibilitychange'));
        });

        await expect
            .poll(async () => sampleTypes(await batches()), { timeout: 10_000 })
            .toContain('ENGINE_STATS');
    });

    test('opting out sends nothing (network assertion)', async ({ page }) => {
        const { query, batches } = telemetryBox(page);
        await page.goto(`/${query}`);
        await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
            timeout: 15_000,
        });
        // Telemetry defaults to disabled — explicit for clarity/robustness
        // against a future default change.
        await page.evaluate(() => (window as any).__setTelemetryEnabled(false));

        let sawTelemetryRequest = false;
        page.on('request', (req) => {
            if (req.url().startsWith(SINK_ORIGIN)) sawTelemetryRequest = true;
        });

        await page.evaluate(async () => {
            await (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'y' });
            await (window as any).__telemetryFlush();
        });
        // The page issued nothing while opted out (CDP delivers the request
        // event before the evaluate's reply, so this is already settled).
        expect(sawTelemetryRequest).toBe(false);

        // Issue #699 - the sink-side absence used to be asserted after a
        // fixed 1 s sleep, which passes vacuously when a stray beacon lands
        // late AND when the sink is down. Replace it with a positive
        // control: opt back in and flush; once THAT batch has landed, the
        // sink must hold exactly it. A beacon sent while opted out was
        // queued before the control and would make the count 2; a dead sink
        // never delivers the control and fails the poll.
        await page.evaluate(async () => {
            (window as any).__setTelemetryEnabled(true);
            await (window as any).__telemetryFlush();
        });
        await expect.poll(async () => (await batches()).length, { timeout: 10_000 }).toBe(1);
        expect(sampleTypes(await batches())).toContain('ENGINE_STATS');
    });
});
