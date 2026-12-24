import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { packageMarkers, shownMarkers } from './helpers/lists';
import { openThroughFileMenu, saveThroughFileMenu } from './helpers/review';

/* Issue #888 — lists of a web page have the numbers the page shows. Two
 * `<ol>`s pasted together were one list (1 2, then 3 4), and `start`, `type`
 * and `value` were not read. The fragment goes through the real paste path (a
 * `paste` event on the hidden textarea, as Ctrl+V fires it); the saved package
 * is counted by `packageMarkers`, which knows nothing of the engine. */

const INPUT = 'textarea[data-nge-hidden-input]';

async function pasteHtml(page: Page, html: string): Promise<void> {
    await page.locator(INPUT).focus();
    await page.evaluate((html) => {
        const data = new DataTransfer();
        data.setData('text/html', html);
        document
            .querySelector('textarea[data-nge-hidden-input]')!
            .dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    }, html);
    await settle(page);
}

const lines = (found: Array<{ text: string; marker: string | null }>): string[] =>
    found.map((l) => (l.marker === null ? l.text : `${l.marker} ${l.text}`));

test('the lists of a web page keep their numbers through a paste, a save and a reopen', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    await pasteHtml(
        page,
        '<ol><li>one</li><li>two</li></ol><p>plain</p><ol><li>three</li><li>four</li></ol>' +
            '<ol start="7" type="a"><li>five</li></ol>' +
            '<ol><li><p>six</p><p>still six</p></li><li>seven<ol style="list-style-type: upper-roman">' +
            '<li>deep</li></ol></li><li value="9">nine</li></ol>',
    );
    const want = [
        ...['1. one', '2. two', 'plain', '1. three', '2. four', 'g. five'],
        ...['1. six', 'still six', '2. seven', 'I. deep', '9. nine'],
    ];
    await expect.poll(async () => lines(await shownMarkers(page))).toEqual(want);
    const saved = await saveThroughFileMenu(page);
    expect(lines(packageMarkers(saved))).toEqual(want);

    await openThroughFileMenu(page, saved);
    await settle(page);
    await expect.poll(async () => lines(await shownMarkers(page))).toEqual(want);

    /* One step back, and the page of before the paste is there. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    await pasteHtml(page, '<ol start="3"><li>x</li></ol>');
    await expect.poll(async () => lines(await shownMarkers(page))).toEqual(['3. x']);
    await page.keyboard.press('Control+Z');
    await expect.poll(async () => lines(await shownMarkers(page))).not.toContain('3. x');
});

test('a web page opened as a file shows the numbers of its lists', async ({ page }) => {
    await boot(page);
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'page.html',
        mimeType: 'text/html',
        buffer: Buffer.from('<body><ol><li>a</ol><ol start=5><li>b<li>c</ol><ul><li>d</ul></body>'),
    });
    await expect
        .poll(async () => lines(await shownMarkers(page)), { timeout: 15_000 })
        .toEqual(['1. a', '5. b', '6. c', '• d']);
});
