import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, settle } from './helpers/editor';

/* Issue #443 - "Reload page (keeps document)" stops the engine, so that the next
 * page finds the whole log. A reload that then did not happen (another script or
 * the browser held it back) left a page that looked alive and answered no key. */

/** The page is in front again and never went away: nothing was reloaded. */
async function stillHere(page: Page): Promise<void> {
    await page.evaluate(() => {
        (window as any).__recovered = false;
        document.dispatchEvent(new Event('visibilitychange'));
    });
}

test('a prepared reload that does not happen: the editor goes on, and no key is lost', async ({
    page,
}) => {
    await boot(page);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('before, ');
    await settle(page);
    await page.evaluate(() => (window as any).__engineClient.prepareCarryOver());
    /* Typed while the page looked alive, into an engine that is not there. */
    await burst(page, [...'meanwhile']);
    await stillHere(page);
    await page.waitForFunction(() => (window as any).__recovered === true);
    await page.keyboard.type(', after');
    await settle(page);
    expect(await documentText(page)).toBe('before, meanwhile, after');
    const { lastRecovery, unsaved } = await page.evaluate(() => {
        const client = (window as any).__engineClient;
        return { lastRecovery: client.lastRecovery, unsaved: client.hasUnsavedChanges };
    });
    expect(lastRecovery).toMatchObject({ cause: 'engine-reload', lostCommands: 0 });
    expect(unsaved, 'the browser asks before it closes the page').toBe(true);
    await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
});
