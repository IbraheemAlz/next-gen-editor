import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issue #668 — a regenerated `<w:pPr>` the #419 splice cannot split (a
 * comment directly inside it) adopted each child's source twin whenever
 * the twin only ADDED attributes. The writer leaves a zero indent out, so
 * after "Decrease indent" took the start indent to 0 the regenerated
 * `<w:ind w:end="360"/>` was a subset of the source `<w:ind w:start="720"
 * w:end="360"/>`, the source bytes were adopted and the save put the old
 * indent back. A twin is now adopted only when it READS as the
 * regenerated child.
 *
 * Everything under test goes through the REAL UI: the File menu's file
 * input opens the package, the hidden textarea takes the keys, the
 * Paragraph shelf's "Decrease indent" button clears the indent, and the
 * File menu's Save downloads the package — opened again through the same
 * file input. Evidence is the downloaded `word/document.xml` and the
 * reopened document's mirror text. */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const BODY =
    '<w:p><w:pPr><!-- kept apart --><w:ind w:start="720" w:end="360"/></w:pPr>' +
    '<w:r><w:t>indented</w:t></w:r></w:p><w:sectPr/>';

async function open(page: Page, name: string, bytes: Uint8Array): Promise<void> {
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name,
        mimeType: DOCX,
        buffer: Buffer.from(bytes),
    });
}

/** File → Save, the downloaded package's bytes. */
async function saveViaMenu(page: Page): Promise<Uint8Array> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return new Uint8Array(readFileSync(await (await download).path()));
}

test('an indent cleared with "Decrease indent" stays cleared in the saved file', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await open(page, 'indented.docx', storedDocx(documentXml(BODY)));
    const paragraphs = page.locator('.a11y-mirror > p');
    await expect(paragraphs).toHaveCount(1, { timeout: 15_000 });
    await expect(paragraphs.nth(0)).toHaveText('indented');

    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+Home');
    const decrease = page.getByRole('button', { name: 'Decrease indent' });
    await expect(decrease).toBeEnabled();
    await decrease.click();

    const saved = await saveViaMenu(page);
    const xml = readZipEntry(saved, 'word/document.xml');
    /* The cleared start indent is gone; the end indent stays. */
    expect(xml).toContain('<w:ind w:end="360"/>');
    expect(xml).not.toContain('w:start="720"');

    /* The saved file opens as it was saved. */
    await open(page, 'saved.docx', saved);
    await expect(paragraphs.nth(0)).toHaveText('indented', { timeout: 15_000 });
    const again = readZipEntry(await saveViaMenu(page), 'word/document.xml');
    expect(again).not.toContain('w:start="720"');
});
