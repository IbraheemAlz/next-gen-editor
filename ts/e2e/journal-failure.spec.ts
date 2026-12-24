import { test, expect, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { eventLog, failWrites, hurryWorker, snapshotted } from './helpers/event-log';

/* Issue #390 - the command journal (`appendCommand`) is no longer a silent
 * `console.warn`.
 *
 * A failed command-row write is retried on the same 2/4/8 s clock as a
 * failed snapshot write; after the last retry the worker broadcasts the
 * typed `Event::CheckpointState { ok: false, journal_failing: true }` and
 * the recovery banner says commands are not being recorded. A crash loses nothing
 * (#98, `crash-tail.spec.ts`), nor does a page that is loaded anew (#1370). Where
 * the browser does not take its note either, the next one reports the gap in
 * `RecoveryInfo.journalGap`.
 *
 * The worker's writes into `commands` are made to fail for the first N rows,
 * and its clock runs 20 times as fast. */

const BANNER = '.nge-recovery-banner';

/** An edit whose row cannot be written the first `failures` times. */
async function editWithFailingJournal(page: Page, failures?: number) {
    await boot(page);
    /* The boot's own idle snapshot lands first, so the failures are the
       test's and the recovery base is the boot snapshot. */
    await snapshotted(page);
    const tried = await failWrites(page, ['commands'], failures);
    const clock = await hurryWorker(page);
    await page.evaluate(() =>
        (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'x' }),
    );
    /** The waits before each retry (1.5 s is the idle snapshot's). */
    const retries = async () => (await clock.delays()).filter((ms) => ms !== 1500);
    return { tried, retries };
}

test('exhausted command-journal retries raise the "edits are not being recorded" warning (#390)', async ({
    page,
}) => {
    /* The first failure at once, then three retries. */
    const { retries } = await editWithFailingJournal(page);
    const banner = page.locator(BANNER);
    await expect(banner).toBeVisible();
    await expect(banner).toHaveAttribute('role', 'alert');
    await expect(banner).toHaveAttribute('data-kinds', 'journal-failing');
    await expect(banner).toContainText('Your edits are not being recorded');
    await expect(banner).toContainText('Save your work');
    expect(await retries(), 'the last retry is what raises it').toEqual([2000, 4000, 8000]);
    const health = await page.evaluate(() => {
        const c = (window as any).__engineClient;
        return { ...c.checkpointStatus, failureCount: c.checkpointFailures as number };
    });
    expect(health.failing).toBe(true);
    expect(health.journalFailing).toBe(true);
    expect(typeof health.lastError).toBe('string');
    expect(health.failureCount, 'first attempt + 3 retries').toBe(4);

    /* The store heals: the next row lands, the backlog drains, the warning goes. */
    await failWrites(page, ['commands'], 0);
    await page.evaluate(() =>
        (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'y' }),
    );
    await expect(banner).toHaveCount(0);
    expect(
        await page.evaluate(() => (window as any).__engineClient.checkpointStatus.journalFailing),
    ).toBe(false);
});

test('a journal failure that heals within the retries never raises the warning (#390)', async ({
    page,
}) => {
    /* The row fails once; the first retry writes it. */
    const { tried, retries } = await editWithFailingJournal(page, 1);
    await expect.poll(tried).toBeGreaterThanOrEqual(2);
    await eventLog(page);
    expect(await retries()).toEqual([2000]);
    const health = await page.evaluate(() => {
        const c = (window as any).__engineClient;
        return { failures: c.checkpointFailures as number, failing: c.checkpointStatus.failing };
    });
    expect(health).toEqual({ failures: 1, failing: false });
    await expect(page.locator(BANNER)).toHaveCount(0);
});

/** Loaded anew ("Reload page (keeps document)") with an edit that neither the worker
 *  nor the page could write into the log. */
async function reloadWithUnstoredEdit(page: Page, noteTaken: boolean) {
    /* The browser asks before (#98): this user leaves all the same. */
    page.on('dialog', (question) => void question.accept());
    await boot(page);
    await snapshotted(page);
    /* No snapshot lands either: it would hold the edit whose row failed. And the
       page, which has the edit still (#98), cannot write it any better. */
    await failWrites(page, ['commands', 'snapshots']);
    await failWrites(page, ['commands'], undefined, page);
    await page.evaluate(() =>
        (window as any).__dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'lost-edit' }),
    );
    /* The gap is recorded once the write has failed, off the critical path. */
    await expect.poll(async () => (await eventLog(page)).gap).not.toEqual([]);
    if (!noteTaken) {
        await page.evaluate(() => {
            const setItem = Storage.prototype.setItem;
            Storage.prototype.setItem = function (key, value) {
                if (this === localStorage) throw new DOMException('full', 'QuotaExceededError');
                setItem.call(this, key, value);
            };
        });
    }
    await page.evaluate(() => (window as any).__engineClient.prepareCarryOver());
    await page.reload();
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    return page.evaluate(() => (window as any).__engineClient.lastRecovery);
}

test('a page that goes away takes the changes nobody could store along (#390, #1370)', async ({
    page,
}) => {
    const info = await reloadWithUnstoredEdit(page, true);
    expect((await documentText(page)).split('lost-edit'), 'there, and once').toHaveLength(2);
    expect(info).toMatchObject({ journalGap: 0, lostCommands: 0 });
    await expect(page.locator(BANNER), 'so nobody is told of a loss').toHaveCount(0);
});

test('where the browser does not take them either, the next page says so (#390)', async ({
    page,
}) => {
    const info = await reloadWithUnstoredEdit(page, false);
    expect(await documentText(page)).not.toContain('lost-edit');
    expect(info.journalGap, 'the unjournaled commands are reported').toBeGreaterThan(0);
    const banner = page.locator(BANNER);
    await expect(banner).toHaveAttribute('data-kinds', /journal-gap/);
    await expect(banner).toContainText('Some of your latest edits could not be restored');
});
