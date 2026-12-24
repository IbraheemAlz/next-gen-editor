import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { crash, failWrites, snapshotted } from './helpers/event-log';
import { openFile } from './helpers/files';

/* Issues #1427 / #1428 - a snapshot of a long document holds the last step or two in
 * front of it. A crash behind a longer run of Ctrl+Z brings back what was on the
 * screen all the same: from an older snapshot, behind which the steps are made again.
 * After as many Ctrl+Y the newest one will do. */

const LINES = Array.from({ length: 1_200 }, (_, i) => `line ${i}`).join('\n');

async function press(page: Page, key: string, times: number): Promise<void> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
    await settle(page);
}

/** What the document says before and after a crash that no snapshot comes before. */
async function throughACrash(page: Page): Promise<{ before: string; after: string }> {
    const before = await documentText(page);
    const report = await crash(page);
    expect(report).toMatchObject({
        restored: true,
        layoutDependentCommands: 0,
        lostCommands: 0,
        journalGap: 0,
        tailDropped: false,
    });
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
    return { before, after: await documentText(page) };
}

test('a crash behind a run of Ctrl+Z, and of Ctrl+Y, costs nothing', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await openFile(page, {
        name: 'long.txt',
        mimeType: 'text/plain',
        buffer: Buffer.from(LINES),
    });
    await snapshotted(page);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    for (const word of ['one', 'two', 'three', 'four']) {
        await page.keyboard.type(word);
        await page.keyboard.press('Enter');
    }
    const typed = await documentText(page);
    expect(typed).toContain('one\ntwo\nthree\nfour\n');

    await snapshotted(page);
    await failWrites(page, ['snapshots']);
    await press(page, 'ControlOrMeta+z', 6);
    const undone = await throughACrash(page);
    expect(undone.before).toContain('one\n');
    expect(undone.before).not.toContain('two');
    expect(undone.after).toBe(undone.before);

    await press(page, 'ControlOrMeta+y', 6);
    expect(await documentText(page), 'the way forward is there, too').toBe(typed);
    await snapshotted(page);
    await failWrites(page, ['snapshots']);
    await press(page, 'ControlOrMeta+z', 6);
    await press(page, 'ControlOrMeta+y', 6);
    const back = await throughACrash(page);
    expect(back).toEqual({ before: typed, after: typed });
});
