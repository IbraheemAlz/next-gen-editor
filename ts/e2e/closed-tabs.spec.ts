import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { eventLog } from './helpers/event-log';

/* Issue #443 - what was typed in a tab that is gone is offered where the user is.
 * It used to wait until another tab started, and a tab that had just crashed passed
 * for a running one: whoever loaded it again at once found a blank page and no
 * offer. */

const offer = (page: Page) => page.locator('[data-kind="previous-session"]');

/** Presses Recover, and waits until the session is back. */
async function recover(page: Page): Promise<void> {
    await page.evaluate(() => ((window as any).__recovered = false));
    await offer(page).getByRole('button', { name: 'Recover' }).click();
    await page.waitForFunction(() => (window as any).__recovered === true);
}

async function typed(page: Page, text: string): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type(text);
    await settle(page);
    expect((await eventLog(page)).clean, 'the log knows that it is unsaved').toBe(false);
}

test('a closed tab is offered in the one beside it, which nobody loaded again', async ({
    context,
}) => {
    const stays = await context.newPage();
    await stays.clock.install();
    await boot(stays);
    const closed = await context.newPage();
    await boot(closed);
    await typed(closed, 'closed by mistake');
    await closed.close({ runBeforeUnload: false });
    await expect(offer(stays)).toHaveCount(0);

    /* Its look comes once a minute. */
    await stays.clock.runFor(61_000);
    await expect(offer(stays)).toBeVisible();
    await recover(stays);
    expect(await documentText(stays)).toBe('closed by mistake');
    await expect(offer(stays)).toHaveCount(0);
});

test('the first tab, too, whose log every start looks at: one offer, in one tab', async ({
    context,
}) => {
    const first = await context.newPage();
    await boot(first);
    await typed(first, 'typed in the first tab');
    const stays = await context.newPage();
    await stays.clock.install();
    await boot(stays);
    await expect(offer(stays)).toHaveCount(0);
    await first.close({ runBeforeUnload: false });
    await stays.clock.runFor(61_000);
    await expect(offer(stays)).toBeVisible();

    /* Decided here: the next tab finds nothing. */
    await offer(stays).getByRole('button', { name: 'Discard' }).click();
    await expect(offer(stays)).toHaveCount(0);
    const next = await context.newPage();
    await boot(next);
    await settle(next);
    await expect(offer(next)).toHaveCount(0);
});

test('a tab that crashed is offered at once by the next one', async ({ context }) => {
    const crashed = await context.newPage();
    await boot(crashed);
    await typed(crashed, 'typed before the crash');
    const gone = crashed.waitForEvent('crash');
    const cdp = await context.newCDPSession(crashed);
    void cdp.send('Page.crash').catch(() => undefined);
    await gone;

    const next = await context.newPage();
    await boot(next);
    await expect(offer(next)).toBeVisible();
    await recover(next);
    expect(await documentText(next)).toBe('typed before the crash');
});
