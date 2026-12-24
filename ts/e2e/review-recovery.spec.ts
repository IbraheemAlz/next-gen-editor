import { test, expect } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { decide, reviewRows, setTracking } from './helpers/review';
import { openDocx, p } from './helpers/tables';

/* Issue #831 - the engine stops right after a change was typed and accepted in
 * the review pane. The recovery plays the journal back; the change it records
 * is the one the decision was about, so it comes back accepted, and what is
 * still open keeps the time it was made at. */

test('a decision made right before a crash is still made', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    await openDocx(page, 'letter.docx', storedDocx(documentXml(p('Dear reader'))));
    await setTracking(page, true);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.type('s and friends');
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(1);
    await decide(reviewRows(page), 'Accept');
    await expect(reviewRows(page)).toHaveCount(0);

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.evaluate(() => (window as any).__engineClient.armTrap(1));
    await page.keyboard.type('!');
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('!');
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(xml.match(/<w:ins /g)).toHaveLength(1);
    expect(xml.replace(/<w:ins .*?<\/w:ins>/, '').replace(/<[^>]*>/g, '')).toContain(
        'Dear readers and friends',
    );
});
