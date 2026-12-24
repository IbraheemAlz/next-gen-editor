import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, settle, type BurstStep } from './helpers/editor';
import { crash, eventLog, failWrites, snapshotted } from './helpers/event-log';

/* Issue #98 - a crash costs at most the key it happens in.
 *
 * The worker answers a key first and writes it into the browser's storage
 * afterwards. Fast typing lost up to 45 of 60 letters in a crash: those on their
 * way into the storage, and those the engine had not come to. The page keeps
 * both and hands them over. These crashes come INSIDE a command, as real ones
 * do, and nothing is flushed first. */

const BANNER = '.nge-recovery-banner';
const LETTERS = 'acdefghijklmnopqrstuvwxyz0123456789'; // 'B' is Bold to `burst`.

/** The engine dies in the `nth` command from here that is logged. */
async function dieIn(page: Page, nth: number): Promise<void> {
    await page.evaluate(async (nth) => {
        const w = window as any;
        w.__recovered = false;
        await w.__engineClient.armTrap(nth, { inside: true });
    }, nth);
}

/** What the recovery says once the shell is back. */
async function recovery(page: Page): Promise<Record<string, any>> {
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    return page.evaluate(() => (window as any).__engineClient.lastRecovery);
}

async function typeAndDieIn(page: Page, nth: number, steps: BurstStep[]): Promise<any> {
    await dieIn(page, nth);
    await burst(page, steps);
    return recovery(page);
}

/** The first line of the demo page: what was typed in front of it. */
const typedText = async (page: Page): Promise<string> =>
    (await documentText(page)).split('Hello')[0]!;

test('a crash in the middle of fast typing costs one letter, and says so', async ({ page }) => {
    await boot(page);
    await snapshotted(page);
    const report = await typeAndDieIn(page, 20, [...LETTERS]);
    expect(await typedText(page)).toBe(LETTERS.slice(0, 19) + LETTERS.slice(20));
    expect(report).toMatchObject({ lostCommands: 1, journalGap: 0, tailDropped: false });

    const banner = page.locator(BANNER);
    await expect(banner).toHaveAttribute('data-kinds', 'change-lost');
    await expect(banner).toContainText('Your last change was lost');

    /* The letters are typing like any other: one Ctrl+Z takes them back. */
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await typedText(page)).toBe('');
});

test('nothing of it was stored: the next engine writes it down', async ({ page }) => {
    await boot(page);
    await snapshotted(page);
    const base = Math.max(...(await eventLog(page)).snapshots);
    await failWrites(page, ['commands', 'snapshots']);
    const report = await typeAndDieIn(page, 10, [...LETTERS]);
    const typed = LETTERS.slice(0, 9) + LETTERS.slice(10);
    expect(await typedText(page)).toBe(typed);
    expect(report).toMatchObject({ rescuedCommands: typed.length, lostCommands: 1, journalGap: 0 });

    /* No hole is left: a crash of the new engine finds all of it. */
    const { commands, clean } = await eventLog(page);
    const since = commands.filter((seq) => seq > base);
    expect(since.slice(0, typed.length)).toEqual(typed.split('').map((_, i) => base + 1 + i));
    expect(clean, 'the letters are unsaved').toBe(false);
    expect(await crash(page)).toMatchObject({ rescuedCommands: 0, lostCommands: 0, journalGap: 0 });
    expect(await typedText(page)).toBe(typed);
    await expect(page.locator(BANNER)).toHaveCount(0);
});

test('the very first letter: the document is unsaved although nobody answered it', async ({
    page,
}) => {
    await boot(page);
    await snapshotted(page);
    expect((await eventLog(page)).clean).toBe(true);
    await typeAndDieIn(page, 1, ['x', 'y']);
    expect(await typedText(page)).toBe('y');
    expect((await eventLog(page)).clean).toBe(false);
    expect(await page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges)).toBe(true);
});

test('what was typed behind a click is not put in front of it', async ({ page }) => {
    await boot(page);
    await snapshotted(page);
    const report = await typeAndDieIn(page, 2, [
        ...['1', '2', '3'],
        { pointerdown: { x: 300, y: 400 } },
        { pointerup: true },
        ...['4', '5'],
    ]);
    /* The replay has no pages: nobody knows where the click went. */
    expect(await documentText(page)).toMatch(/^13Hello[^45]*$/);
    expect(report).toMatchObject({ lostCommands: 3 });
    await expect(page.locator(BANNER)).toContainText('Your last 3 changes were lost');
});

test('a second crash while the first is being repaired keeps the letters', async ({ page }) => {
    await boot(page);
    await snapshotted(page);
    await typeAndDieIn(page, 12, [...LETTERS]);
    const typed = LETTERS.slice(0, 11) + LETTERS.slice(12);
    expect(await typedText(page)).toBe(typed);
    const report = await typeAndDieIn(page, 5, [...'uvwxyz']);
    /* Select All stood over the text: the `u` took its place. */
    expect(report).toMatchObject({ lostCommands: 1 });
    expect(await documentText(page)).toBe('uvwxz');
});
