import { test, expect, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';

/* Issue #645 - a background tab is not a dead tab.
 *
 * Tab liveness (#426: which tab owns which event log) used to be a
 * main-thread `setInterval` heartbeat with a 6 s stale bound. A hidden tab's
 * timers fire once a minute and a frozen tab's not at all, so a tab booting
 * next to a frozen one judged it gone: it took the frozen tab's PRIMARY log,
 * set its unsaved session aside as "previous" and INIT cleared it under the
 * live page. Now every page holds a Web Lock for its tab while it runs, and
 * a peer asks `navigator.locks.query()`.
 *
 * Page A types (unsaved), then its main thread is stopped; page B boots with
 * a clock two minutes ahead, so for B the last beat of A is older than any
 * stale bound. Headless Chrome keeps every
 * page visible and does not apply `Page.setWebLifecycleState frozen` to a
 * visible page (measured: its timers kept firing), so the spec stops A with
 * the debugger (`Debugger.pause`) - for liveness the same thing as a frozen
 * tab: no timer runs, no beat is written, the page and its lock stay alive. */

const BANNER = '.nge-recovery-banner[data-kinds~="previous-session"]';

function acceptDialogs(page: Page): void {
    page.on('dialog', (d) => void d.accept());
}

/** The tab token and log database of `page` (issue #426). */
async function tabOf(page: Page): Promise<{ token: string; db: string }> {
    return page.evaluate(
        () => JSON.parse(sessionStorage.getItem('nge.tab') ?? '{}') as { token: string; db: string },
    );
}

/** Read the primary database from `page` (IndexedDB is per origin): the
 *  clean marker, the command row count and the archive entry count. */
async function primaryLog(
    page: Page,
): Promise<{ clean: boolean | null; commands: number; archived: number }> {
    return page.evaluate(
        () =>
            new Promise((resolve, reject) => {
                const open = indexedDB.open('engine-log');
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const db = open.result;
                    const tx = db.transaction(['meta', 'commands', 'archive'], 'readonly');
                    const marker = tx.objectStore('meta').get('clean');
                    const commands = tx.objectStore('commands').count();
                    const entries = IDBKeyRange.upperBound([], true);
                    const archived = tx.objectStore('archive').count(entries);
                    tx.oncomplete = () => {
                        db.close();
                        const row = marker.result as { clean?: boolean } | undefined;
                        resolve({
                            clean: typeof row?.clean === 'boolean' ? row.clean : null,
                            commands: commands.result,
                            archived: archived.result,
                        });
                    };
                    tx.onerror = () => reject(tx.error);
                };
            }),
    );
}

test("a stopped (frozen) tab keeps its live log: a tab booting next to it neither archives nor clears it", async ({
    context,
}) => {
    test.setTimeout(120_000);
    const a = await context.newPage();
    acceptDialogs(a);
    await boot(a);
    await a.locator('.editor-page').first().click({ position: { x: 40, y: 40 } });
    await a.keyboard.type('frozen tab words');
    await expect.poll(() => documentText(a)).toContain('frozen tab words');
    const tabA = await tabOf(a);
    expect(tabA.db).toBe('engine-log');
    await expect.poll(async () => (await primaryLog(a)).clean).toBe(false);

    /* Stop A: none of its timers run, so its heartbeat goes stale. The
       debugger stops a page at its next statement, and that is `next`. */
    const cdp = await context.newCDPSession(a);
    await cdp.send('Debugger.enable');
    const stopped = new Promise((resolve) => cdp.once('Debugger.paused', resolve));
    await cdp.send('Debugger.pause');
    const next = a.evaluate(() => 'running again');
    await stopped;

    const b = await context.newPage();
    acceptDialogs(b);
    await b.addInitScript(() => {
        const now = Date.now;
        Date.now = () => now() + 120_000;
    });
    await boot(b);
    /* A's beat really is past every bound (6 s without its lock, 90 s where
       there are no locks; A wrote none while stopped) ... */
    const beatAge = await b.evaluate(
        (token) =>
            Date.now() -
            (JSON.parse(localStorage.getItem(`nge.tab-hb.${token}`) ?? '{"at":0}') as { at: number })
                .at,
        tabA.token,
    );
    expect(beatAge).toBeGreaterThan(90_000);
    /* ... yet B treats A as running: its own database, no offer. */
    expect((await tabOf(b)).db).toMatch(/^engine-log-.+/);
    await expect(b.locator('.nge-shell')).toBeVisible();
    await expect(b.locator(BANNER)).toHaveCount(0);
    /* A's log is untouched: still unsaved, still holding its commands, and
       nothing was set aside. */
    const log = await primaryLog(b);
    expect(log.clean).toBe(false);
    expect(log.commands).toBeGreaterThan(0);
    expect(log.archived).toBe(0);

    await cdp.send('Debugger.resume');
    await cdp.send('Debugger.disable');
    expect(await next).toBe('running again');
    expect(await documentText(a)).toContain('frozen tab words');
    expect((await tabOf(a)).db).toBe('engine-log');
    expect(await documentText(b)).not.toContain('frozen tab words');
});
