import { test, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, documentText } from './helpers/editor';
import { pdfPagePieces } from './helpers/pdf-text';

/* Issue #680 — the text layer of an exported PDF is exactly the document's
 * text. Vocalised Arabic shapes every letter + harakah into a CLUSTER of
 * two glyphs (base + mark), and one mark glyph serves every letter it sits
 * on. The `/ToUnicode` CMap used to give every glyph of a cluster the whole
 * cluster (`كَ` copied as `كَكَ`) and to freeze a shared glyph's decode at
 * its first use; now each glyph decodes to its own character and a cluster
 * the map cannot spell carries an `/ActualText`.
 *
 * Everything under test goes through the REAL UI: the Arabic is typed into
 * the hidden textarea, the PDF comes from File → Export → PDF… → PDF/A-2u
 * and is read back from the download with an independent PDF text reader
 * (`helpers/pdf-text.ts`: fonts resolved by reference, `/ActualText`
 * honoured). Headless Chrome is fine here: no pixel is looked at. */

/** "The boy wrote": a fatha on three different letters, sukun, damma. */
const ARABIC = 'كَتَبَ الْوَلَدُ';

test('File → Export → PDF/A-2u: the downloaded text layer is the typed Arabic', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);

    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.insertText(ARABIC);
    await expect.poll(() => documentText(page)).toBe(ARABIC);

    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: 'Export', exact: true }).click();
    await page.getByRole('menuitem', { name: 'PDF…', exact: true }).click();
    await page
        .locator('.nge-fm__item[data-nge-command="EXPORT_PDF"]', { hasText: 'PDF/A-2u' })
        .click();
    const file = await download;
    expect(file.suggestedFilename()).toMatch(/\.pdf$/);
    const pdf = readFileSync(await file.path());
    expect(pdf.subarray(0, 8).toString('latin1')).toBe('%PDF-1.7');

    const pages = pdfPagePieces(pdf);
    expect(pages).toHaveLength(1);
    /* One paragraph, one RTL line: its pieces read right to left. */
    const line = pages[0]!.slice(0, pages[0]!.indexOf('\n'));
    const text = [...line].reverse().join('');
    expect(text).toBe(ARABIC);
    /* A copy that lost or doubled a harakah would differ in length. */
    expect([...text].length).toBe([...ARABIC].length);
});
