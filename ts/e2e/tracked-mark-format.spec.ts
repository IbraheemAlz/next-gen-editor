import { readFileSync } from 'node:fs';
import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './zip-append';

/* Issue #372 — formatting a whole paragraph with Track Changes on records
 * the paragraph MARK's change too. Since #489 Ctrl+A formats every mark,
 * but in review mode only the TEXT recorded a `<w:rPrChange>`: the marks
 * took the new formatting silently, Reject left them changed and the saved
 * `<w:pPr><w:rPr>` carried no record.
 *
 * Real UI end to end: typed paragraphs, the toolbar's Track changes toggle,
 * Ctrl+A and Ctrl+B on the hidden textarea, the review pane's rows and
 * their Accept / Reject buttons, File → Save (the download) and File →
 * Open of it. Assertions read the review pane (`revisions_snapshot`) and
 * the downloaded `word/document.xml` (engine truth, valid under headless
 * Chrome — the canvas is never screenshotted). */

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');

/** File → Save; the downloaded `.docx` bytes. */
async function saveThroughFileMenu(page: Page): Promise<Buffer> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return readFileSync(await (await download).path());
}

/** File → Open of `bytes`. */
async function openThroughFileMenu(page: Page, bytes: Buffer): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'tracked-marks.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: bytes,
    });
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);
}

const documentXml = (bytes: Buffer): string =>
    new TextDecoder().decode(readZipEntry(bytes, 'word/document.xml'));

/** How many paragraph MARKS of `xml` carry a `<w:rPrChange>` (it is the
 *  mark `<w:rPr>`'s last child, right before `</w:pPr>`). */
const markRecords = (xml: string): number =>
    xml.split('</w:rPrChange></w:rPr></w:pPr>').length - 1;

test('Ctrl+A + Ctrl+B in review mode records each paragraph mark, saves it and resolves it (#372)', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('first paragraph');
    await page.keyboard.press('Enter');
    await page.keyboard.type('second paragraph');
    await settle(page);

    const track = await ribbonTool(page, 'Review', 'Track changes');
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');

    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('ControlOrMeta+b');
    await settle(page);

    const sidebar = page.getByRole('complementary', { name: 'Track changes' });
    const rows = sidebar.locator('.nge-tc__row');
    const markRows = rows.filter({ hasText: 'Paragraph mark formatted' });
    const refresh = () => sidebar.getByRole('button', { name: 'Refresh' }).click();
    await refresh();
    await expect(rows).toHaveCount(4);
    await expect(markRows).toHaveCount(2);

    /* Saved: two text records and one record per mark. */
    const saved = await saveThroughFileMenu(page);
    const xml = documentXml(saved);
    expect(xml.match(/<w:rPrChange /g) ?? []).toHaveLength(4);
    expect(markRecords(xml)).toBe(2);
    expect(xml).toMatch(/<w:pPr>(?:(?!<\/w:pPr>).)*<w:b\/>(?:(?!<\/w:pPr>).)*<w:rPrChange /);

    /* Reopened: the marks are review items again; Reject one by its row. */
    await openThroughFileMenu(page, saved);
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('first paragraph', {
        timeout: 15_000,
    });
    await refresh();
    await expect(rows).toHaveCount(4);
    await expect(markRows).toHaveCount(2);
    await markRows.first().getByRole('button', { name: 'Reject revision' }).click();
    await expect(rows).toHaveCount(3);
    await expect(markRows).toHaveCount(1);
    const oneLeft = documentXml(await saveThroughFileMenu(page));
    expect(markRecords(oneLeft)).toBe(1);

    /* Accept the other: its mark stays bold, with no record. */
    await markRows.first().getByRole('button', { name: 'Accept revision' }).click();
    await expect(markRows).toHaveCount(0);
    await expect(rows).toHaveCount(2);
    const none = documentXml(await saveThroughFileMenu(page));
    expect(markRecords(none)).toBe(0);
    expect(none).toMatch(/<w:b\/><w:bCs\/>(?:(?!<\/w:pPr>).)*<\/w:rPr><\/w:pPr>/);
});
