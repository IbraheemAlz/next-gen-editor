import { test, expect, type Page } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { boot, documentText } from './helpers/editor';
import { crash, eventLog, failWrites, hurryWorker, snapshotted } from './helpers/event-log';
import { openFile } from './helpers/files';

/** Sends `n` commands that change nothing: every one is a row of the log. */
async function flood(page: Page, n: number): Promise<void> {
    await page.evaluate(
        (n) => Promise.all(Array.from({ length: n }, () => (window as any).__dispatch({ type: 'PING' }))),
        n,
    );
}

/** One write into the log, as damaged or evicted storage would leave it: the
 *  snapshots `unreadable`, and with `packages: 'lost'` no source package. */
async function damage(
    page: Page,
    { unreadable = [], packages }: { unreadable?: number[]; packages?: 'lost' },
): Promise<void> {
    await page.evaluate(
        ({ unreadable, packages }) =>
            new Promise<void>((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction(['snapshots', 'packages'], 'readwrite');
                    for (const seq of unreadable) {
                        const bytes = new Uint8Array([0xde, 0xad, 0xbe, 0xef]);
                        tx.objectStore('snapshots').put({ seq, bytes });
                    }
                    if (packages === 'lost') tx.objectStore('packages').clear();
                    tx.onerror = () => reject(tx.error);
                    tx.oncomplete = () => {
                        db.close();
                        resolve();
                    };
                };
            }),
        { unreadable, packages },
    );
}

const insert = (page: Page, text: string): Promise<unknown> =>
    page.evaluate((t) => (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: t }), text);

/* D2.6 exit gate: event-log replay + sequence continuity. Flood enough
   commands to trigger a snapshot (SNAPSHOT_EVERY = 200), force a crash,
   recover, and verify the recovered worker resumes its log sequence past
   the pre-crash maximum — never restarting at 0. */
test('event log replays and sequence continuity survives a crash', async ({ page }) => {
    await boot(page);
    await flood(page, 250);
    const before = await eventLog(page);
    const preMaxSeq = Math.max(...before.commands);

    await crash(page);

    /* One command on the recovered worker: its seq is past the pre-crash
       maximum — proof the sequence did not restart at 0. */
    await flood(page, 1);
    const postMaxSeq = Math.max(...(await eventLog(page)).commands);

    console.log(
        `[event-log] preMaxSeq=${preMaxSeq} snapshotSeqs=${before.snapshots.join(',')} ` +
            `postMaxSeq=${postMaxSeq}`,
    );
    /* Issue #85 — an IDLE snapshot (1.5 s after the flood) may land before
       the read and become the newest row, so the cadence proof is "a snapshot
       at SNAPSHOT_EVERY exists", not "the newest is at SNAPSHOT_EVERY". */
    expect(before.snapshots, 'snapshot persisted at SNAPSHOT_EVERY').toContain(200);
    expect(preMaxSeq).toBeGreaterThanOrEqual(250);
    expect(postMaxSeq, 'log sequence continued past the pre-crash max').toBeGreaterThan(preMaxSeq);
});

/* The boot seed `setupEngine` paints (see crash-recovery.spec.ts). */
const SEED = 'Hello world مرحبا بالعالم';

/* Issue #241 — a pruned log must never leave recovery without a
   replayable base. Flood past four cadence snapshots so `persistSnapshot`
   prunes (the oldest snapshot AND every command up to it — the boot
   `RENDER_PAGE` included — are gone), then make the NEWEST snapshot
   unreadable. Before #241 recovery only ever tried that one snapshot: it
   failed, the engine replayed the pruned tail onto a fresh document, and
   the shell re-seeded — the document was lost. Now recovery falls back
   to the next older snapshot, whose full tail the pruning invariant
   keeps. With EVERY snapshot unreadable the loss is unavoidable, and
   `RecoveryInfo.logTruncated` reports it instead of passing silently. */
for (const corrupt of ['newest', 'all'] as const) {
    test(`pruned log + ${corrupt} snapshot unreadable: ${
        corrupt === 'newest' ? 'recovery falls back, document survives' : 'loss is reported'
    }`, async ({ page }) => {
        await boot(page);
        await insert(page, 'KEEP-241 ');
        /* Four cadence snapshots (200/400/600/800): the fourth prunes. */
        await flood(page, 850);
        /* The idle one too: no write races the damage. */
        await snapshotted(page);
        const before = await eventLog(page);

        await damage(page, {
            unreadable: corrupt === 'newest' ? [Math.max(...before.snapshots)] : before.snapshots,
        });
        const info = await crash(page);

        console.log(
            `[event-log #241] snaps=${before.snapshots.join(',')} ` +
                `firstCmd=${Math.min(...before.commands)} pruned<=${before.pruned} ` +
                `fallbacks=${info.snapshotFallbacks} restored=${info.restored} ` +
                `truncated=${info.logTruncated}`,
        );
        /* Pruning really happened: the head of the log (the boot
           RENDER_PAGE) is gone, and so is every snapshot at or before
           the pruning point — only newer ones, each with its full tail,
           remain. Issue #268 — except the pinned base, which is never
           pruned (its own tail is). */
        expect(before.pruned).toBeGreaterThanOrEqual(200);
        expect(Math.min(...before.commands)).toBe(before.pruned + 1);
        const regular = before.snapshots.filter((seq) => seq !== before.pinned);
        expect(Math.min(...regular)).toBeGreaterThan(before.pruned);
        expect(before.snapshots).toContain(before.pinned);

        const banner = page.locator('.nge-recovery-banner');
        if (corrupt === 'newest') {
            expect(info.snapshotFallbacks).toBe(1);
            expect(info.restored).toBe(true);
            expect(info.layoutRestored).toBe(true);
            expect(info.logTruncated).toBe(false);
            expect(info.pinnedBase).toBe(false);
            expect(info.tailDropped).toBe(false);
            expect(await documentText(page)).toBe(`KEEP-241 ${SEED}`);
            /* Issue #315 — a fallback that still replayed its full tail
               lost nothing: no banner. */
            await expect(banner).toHaveCount(0);
        } else {
            expect(info.snapshotFallbacks).toBe(before.snapshots.length);
            expect(info.restored).toBe(false);
            expect(info.logTruncated).toBe(true);
            /* Issue #315 — the total loss is visible, with what to do. */
            await expect(banner).toBeVisible();
            await expect(banner).toHaveAttribute('role', 'alert');
            await expect(banner).toHaveAttribute('data-kinds', 'log-truncated');
        }
    });
}

/* Issue #268 — the pinned base. A document's first snapshot is pinned
   (the session's first, and the first after every OPEN_DOCUMENT): never
   pruned, so even when pruning has dropped its tail and EVERY other
   snapshot is unreadable, recovery restores it instead of losing the
   document (the #241 'all' case above corrupts the pinned row too). Its
   tail is gone, so the document comes back as of the pinned snapshot —
   the edit made after it is lost, and `RecoveryInfo.tailDropped` says so.
   The recovered engine then snapshots at the log head straight away, so
   the next recovery does not replay rows it never applied. */
const PIN_FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/simple_text.docx', import.meta.url),
);
test('pruned log + all but the pinned base unreadable: the pinned base restores', async ({
    page,
}) => {
    await boot(page);
    /* The session's first snapshot is pinned ... */
    await snapshotted(page);
    const session = (await eventLog(page)).pinned!;
    /* ... and with a new document its own first one, holding the insert. */
    await openFile(page, PIN_FIXTURE);
    await insert(page, 'PIN-268 ');
    await snapshotted(page);
    const pinned = (await eventLog(page)).pinned!;
    expect(pinned).toBeGreaterThan(session);
    const pinnedText = await documentText(page);

    /* An edit after the pin, then four cadence snapshots: pruning
       drops the pinned base's tail (the edit included). */
    await insert(page, 'LOST ');
    await flood(page, 850);
    await snapshotted(page);
    const before = await eventLog(page);
    const preMaxSeq = Math.max(...before.commands);

    await damage(page, { unreadable: before.snapshots.filter((seq) => seq !== pinned) });
    const info = await crash(page);
    const text = await documentText(page);
    /* The immediate re-snapshot at the log head: the next recovery replays
       nothing stale. */
    await expect
        .poll(async () => Math.max(...(await eventLog(page)).snapshots))
        .toBeGreaterThanOrEqual(preMaxSeq);

    console.log(
        `[event-log #268] pinned=${pinned} snaps=${before.snapshots.join(',')} ` +
            `pruned<=${before.pruned} fallbacks=${info.snapshotFallbacks} ` +
            `pinnedBase=${info.pinnedBase} tailDropped=${info.tailDropped}`,
    );
    /* Set-up: the pinned base survived pruning, which passed it. */
    expect(before.snapshots).toContain(pinned);
    expect(before.pruned).toBeGreaterThan(pinned);
    expect(before.snapshots.length).toBeGreaterThanOrEqual(4);

    expect(info.restored, 'the pinned base restored').toBe(true);
    expect(info.pinnedBase).toBe(true);
    expect(info.tailDropped).toBe(true);
    expect(info.logTruncated).toBe(false);
    expect(info.layoutRestored).toBe(true);
    expect(info.snapshotFallbacks).toBe(before.snapshots.length - 1);
    /* The document survives, as of the pinned snapshot. */
    expect(pinnedText).toContain('PIN-268 ');
    expect(text).toBe(pinnedText);
    expect(text).not.toContain('LOST');

    /* Issue #315 — the lost edits are visible: a dismissible alert names
       the snapshot time the document came back from and what to do. */
    expect(typeof info.baseSnapshotAt).toBe('number');
    const banner = page.locator('.nge-recovery-banner');
    await expect(banner).toBeVisible();
    await expect(banner).toHaveAttribute('role', 'alert');
    await expect(banner).toHaveAttribute('data-kinds', 'tail-dropped');
    /* The notice copy (title, snapshot time, advice) is unit-tested in
       packages/core/src/recovery.test.ts (#332); here only the wiring. */
    /* …and the Dev HUD carries the raw flags. */
    await page.evaluate(() => window.dispatchEvent(new Event('nge-toggle-hud')));
    await expect(page.locator('.nge-hud__recovery-base')).toContainText('pinned snapshot');
    await expect(page.locator('.nge-hud__recovery-losses')).toHaveText('tail dropped');
    await expect(page.locator('.nge-hud__recovery-losses')).toHaveClass(/nge-hud__recovery-losses--warn/);
    /* Dismissible. */
    await banner.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(banner).toHaveCount(0);
});

/* Issue #315 — package lost. An opened `.docx` is snapshotted detached
   (#212); pruning then drops the logged `OPEN_DOCUMENT` (so the bare log
   cannot re-open the file), and the `packages` row is lost (damaged /
   evicted storage — #314 keeps a failed write from doing this). Every
   retained base restores only WITHOUT the package: the recovered session
   would save through the minimal writer, dropping the original file's
   sibling parts. That must be visible, with what to do about it. */
test('pruned log + the package row lost: the recovered loss is visible (#315)', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, PIN_FIXTURE);
    await insert(page, 'PKG-315 ');
    /* Cadence snapshots past the open: pruning drops it. */
    await flood(page, 850);
    await snapshotted(page);
    const before = await eventLog(page);
    const textBefore = await documentText(page);

    await damage(page, { packages: 'lost' });
    const info = await crash(page);
    const text = await documentText(page);

    console.log(
        `[event-log #315] snaps=${before.snapshots.join(',')} pruned<=${before.pruned} ` +
            `packages=${before.packages.length} restored=${info.restored} ` +
            `packageLost=${info.packageLost} packageFallbacks=${info.packageFallbacks}`,
    );
    /* Set-up: pruned past the open, and the package had been stored. */
    expect(before.pruned).toBeGreaterThanOrEqual(200);
    expect(before.packages).toHaveLength(1);

    expect(info.restored).toBe(true);
    expect(info.packageLost).toBe(true);
    expect(info.tailDropped).toBe(false);
    expect(info.logTruncated).toBe(false);
    /* The text itself survived — only the original file's other parts did not. */
    expect(text).toBe(textBefore);
    expect(text).toContain('PKG-315 ');

    const banner = page.locator('.nge-recovery-banner');
    await expect(banner).toBeVisible();
    await expect(banner).toHaveAttribute('role', 'alert');
    await expect(banner).toHaveAttribute('data-kinds', 'package-lost');
    await page.evaluate(() => window.dispatchEvent(new Event('nge-toggle-hud')));
    await expect(page.locator('.nge-hud__recovery-losses')).toHaveText('package lost');
});

/* Issue #333 - a failed snapshot WRITE is retried on its own clock (2 s,
   4 s, 8 s), independent of new commands; after the last retry fails the
   shell says the log is not being checkpointed. The worker's writes into
   `snapshots` are made to fail, and its clock runs 20 times as fast. */
async function editWithFailingSnapshots(page: Page, failures?: number) {
    await boot(page);
    /* The boot's own idle snapshot, so the failures are the test's. */
    await snapshotted(page);
    const tried = await failWrites(page, ['snapshots'], failures);
    const clock = await hurryWorker(page);
    await page.evaluate(() => {
        const w = window as any;
        w.__warned = new Promise((resolve) =>
            w.__engineClient.subscribe((evt: any) => {
                if (evt.type === 'CHECKPOINT_STATE' && !evt.ok) resolve(evt.failures);
            }),
        );
    });
    await insert(page, 'x');
    /** The waits before each retry (1.5 s is the idle snapshot's). */
    const retries = async () => (await clock.delays()).filter((ms) => ms !== 1500);
    /** How many writes had failed when the shell was warned. Not the count a
     *  moment later: the banner takes room, the page reports its new size, and
     *  the snapshot after that command fails as well. */
    const warnedAfter = () => page.evaluate(() => (window as any).__warned as Promise<number>);
    return { tried, retries, warnedAfter };
}

test('a failed snapshot write is retried without new commands; the third attempt lands (#333)', async ({
    page,
}) => {
    /* The idle snapshot fails, a retry fails, the next one lands: no further
       typing in between. */
    const { tried, retries } = await editWithFailingSnapshots(page, 2);
    await expect.poll(tried).toBe(3);
    const { commands, snapshots } = await eventLog(page);
    expect(Math.max(...snapshots), 'the edit is in it').toBe(Math.max(...commands));
    expect(await retries()).toEqual([2000, 4000]);
    const stats = await page.evaluate(() => {
        const c = (window as any).__engineClient;
        return { failures: c.checkpointFailures, failing: c.checkpointStatus.failing };
    });
    expect(stats.failures, 'two failed writes counted').toBe(2);
    expect(stats.failing).toBe(false);
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
});

test('exhausted snapshot-write retries raise the "not being checkpointed" warning (#333)', async ({
    page,
}) => {
    const { retries, warnedAfter } = await editWithFailingSnapshots(page);
    const banner = page.locator('.nge-recovery-banner');
    await expect(banner).toBeVisible();
    await expect(banner).toHaveAttribute('role', 'alert');
    await expect(banner).toHaveAttribute('data-kinds', 'checkpoint-failing');
    expect(await retries(), 'the last retry is what raises it').toEqual([2000, 4000, 8000]);
    expect(await warnedAfter(), 'initial write + 3 retries').toBe(4);

    /* The store heals: the next checkpoint lands and the warning goes. */
    await failWrites(page, ['snapshots'], 0);
    await insert(page, 'y');
    await expect(banner).toHaveCount(0);
});
