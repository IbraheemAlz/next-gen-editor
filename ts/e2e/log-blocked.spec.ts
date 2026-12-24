/* Issue #1128 - the browser does not let the editor keep its session log: the
 * site's data is blocked, the disk is full, the database is damaged. The editor
 * starts all the same, and says that nothing is recorded. */
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { endTrouble, troubleLog } from './helpers/blocked-log';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { crash, eventLog, hurryWorker } from './helpers/event-log';
import { openDocx } from './helpers/tables';

const BAR = '.nge-recovery-banner';

/** Types over what is there, as a user does. */
async function write(page: Page, text: string): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await expect.poll(() => documentText(page)).toBe(text);
}

async function reload(page: Page): Promise<void> {
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
}

test('the editor starts without its log, and says that edits are not recorded', async ({ page }) => {
    await troubleLog(page, 'open');
    await boot(page);
    await hurryWorker(page);
    await write(page, 'Written all the same.');
    await expect(page.locator(BAR)).toHaveAttribute('data-kinds', 'journal-failing');
    await expect(page.locator(BAR)).toContainText('Your edits are not being recorded');

    /* The browser lets it in again: everything typed so far is in the log. */
    await endTrouble(page);
    await page.keyboard.press('End');
    await page.keyboard.type(' And more.');
    await expect(page.locator(BAR)).toHaveCount(0);
    expect(await eventLog(page)).toMatchObject({ clean: false, gap: [] });
    expect((await crash(page)).logTruncated).toBe(false);
    expect(await documentText(page)).toBe('Written all the same. And more.');
});

/* The page has what the browser does not store (#98). */
test('a crash without a log brings this document back, never that of an earlier session', async ({
    page,
}) => {
    page.on('dialog', (d) => void d.accept());
    await boot(page);
    await write(page, 'Of last week.');
    await expect.poll(async () => (await eventLog(page)).clean).toBe(false);

    await troubleLog(page, 'write');
    await reload(page);
    await write(page, 'Of today.');
    expect(await crash(page)).toMatchObject({ logTruncated: false, lostCommands: 0 });
    expect(await documentText(page)).toBe('Of today.');
});

test('a file that is opened without a log comes back after a crash, with what was typed in it', async ({
    page,
}) => {
    await troubleLog(page, 'write');
    await boot(page);
    /* The page knows it from the first row that could not be written. */
    await page.keyboard.type('x');
    await expect
        .poll(() => page.evaluate(() => (window as any).__engineClient.checkpointStatus.failures))
        .toBeGreaterThan(0);
    const plan = storedDocx(documentXml('<w:p><w:r><w:t>The plan</w:t></w:r></w:p>'));
    await openDocx(page, 'plan.docx', plan);
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.type(' of today');
    await settle(page);
    expect(await crash(page)).toMatchObject({ logTruncated: false, lostCommands: 0 });
    expect(await documentText(page)).toBe('The plan of today');
});

test('unsaved edits the start could not look at are offered when the log is back', async ({
    page,
}) => {
    page.on('dialog', (d) => void d.accept());
    await boot(page);
    await write(page, 'Of last week.');
    await expect.poll(async () => (await eventLog(page)).firstWords).toBe('Of last week.');

    await troubleLog(page, 'open', 'everywhere');
    await reload(page);
    await write(page, 'Of today.');
    const offer = page.locator('.nge-kept-document');
    await expect(offer).toHaveCount(0);

    await hurryWorker(page);
    await endTrouble(page);
    await page.keyboard.press('End');
    await page.keyboard.type(' And more.');
    await expect(offer).toHaveText('Of last week.');
    await page.getByRole('button', { name: 'Recover', exact: true }).click();
    await expect
        .poll(() => documentText(page).catch(() => ''), { timeout: 20_000 })
        .toBe('Of last week.');
    /* And what was written without a log is not lost for it. */
    await expect(offer).toHaveText('Of today. And more.');
});

/* Not a fake: Chrome's own setting, which refuses `localStorage`, the locks and
 * every database alike. */
test('the editor starts in a browser that keeps no data for any site', async ({
    playwright,
    channel,
    launchOptions,
    baseURL,
}) => {
    /* Beside the profiles of the other tests: on a busy disk Chrome took more
     * than half a minute to make one. */
    const profile = mkdtempSync(join(tmpdir(), 'nge-blocked-'));
    mkdirSync(join(profile, 'Default'));
    writeFileSync(
        join(profile, 'Default', 'Preferences'),
        JSON.stringify({ profile: { default_content_setting_values: { cookies: 2 } } }),
    );
    const chrome = await playwright.chromium.launchPersistentContext(profile, {
        ...launchOptions,
        channel,
        baseURL,
    });
    try {
        const page = await chrome.newPage();
        await boot(page);
        await expect(page.evaluate(() => localStorage.length)).rejects.toThrow('Access is denied');
        await write(page, 'Written all the same.');
    } finally {
        await chrome.close();
        rmSync(profile, { recursive: true, force: true });
    }
});
