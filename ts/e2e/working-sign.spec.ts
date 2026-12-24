import { expect, test } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* A command that takes seconds (the margins of a book, Replace All) moves
 * nothing on the page until it is done, and no key shows meanwhile. The status
 * bar says that the editor is at work. */

test('a second of waiting for the engine shows in the status bar, and goes with the answer', async ({
    page,
}) => {
    await boot(page);
    const bar = page.locator('.nge-statusbar');
    await page.keyboard.type('quick');
    await settle(page);
    await expect(bar).not.toContainText('Working');

    /* The answers of the engine stay on their way until `release`. */
    await page.evaluate(() => {
        const client = (window as any).__engineClient;
        const handle = client.handle.bind(client);
        const held: unknown[] = [];
        client.handle = (msg: unknown) => void held.push(msg);
        (window as any).__release = () => {
            client.handle = handle;
            for (const msg of held.splice(0)) handle(msg);
        };
    });
    await page.keyboard.type(' brown');
    await expect(bar).toContainText('Working…');
    await page.evaluate(() => (window as any).__release());
    await expect(bar).not.toContainText('Working');
    await settle(page);
    await expect(bar).toContainText('words');
});
