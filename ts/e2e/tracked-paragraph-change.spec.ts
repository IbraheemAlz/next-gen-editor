import { readFileSync } from 'node:fs';
import { test, expect, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issue #382 — a paragraph-property change tracked in Word
 * (`<w:pPrChange>`: the paragraph was right-aligned, a reviewer centred
 * it) is a review item. Before the fix the element only rode the pPr grab
 * bag: the review pane did not list it and Accept all / Reject all left it
 * in the saved file.
 *
 * Real UI: File → Open of an in-memory package (`helpers/docx.ts`, no
 * binary fixture), the review pane's row and its Reject / Accept buttons,
 * File → Save. Assertions read the review pane (`revisions_snapshot`) and
 * the downloaded `word/document.xml` (engine truth, valid under headless
 * Chrome). */

const DOCX = storedDocx(
    documentXml(
        '<w:p><w:pPr><w:jc w:val="center"/>' +
            '<w:pPrChange w:id="7" w:author="Ann" w:date="2026-03-01T00:00:00Z">' +
            '<w:pPr><w:jc w:val="right"/></w:pPr></w:pPrChange></w:pPr>' +
            '<w:r><w:t>changed</w:t></w:r></w:p>' +
            '<w:p><w:r><w:t>plain</w:t></w:r></w:p><w:sectPr/>',
    ),
);

async function openThroughFileMenu(page: Page): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'paragraph-change.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(DOCX),
    });
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('changed', {
        timeout: 15_000,
    });
}

/** File → Save; the downloaded `word/document.xml`. */
async function savedDocumentXml(page: Page): Promise<string> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const bytes = readFileSync(await (await download).path());
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

for (const action of ['Reject', 'Accept'] as const) {
    test(`a tracked paragraph-property change is listed and ${action.toLowerCase()}ed from the review pane (#382)`, async ({
        page,
    }) => {
        test.setTimeout(90_000);
        await boot(page);
        await openThroughFileMenu(page);

        const sidebar = page.getByRole('complementary', { name: 'Track changes' });
        const rows = sidebar.locator('.nge-tc__row');
        await sidebar.getByRole('button', { name: 'Refresh' }).click();
        await expect(rows).toHaveCount(1);
        await expect(rows.first()).toContainText('Paragraph formatted');
        await expect(rows.first()).toContainText('Ann');

        await rows.first().getByRole('button', { name: `${action} revision` }).click();
        await expect(rows).toHaveCount(0);

        const xml = await savedDocumentXml(page);
        expect(xml).not.toContain('pPrChange');
        if (action === 'Accept') {
            /* The centring stays. */
            expect(xml).toContain('<w:jc w:val="center"/>');
        } else {
            /* The recorded right alignment is back. */
            expect(xml).not.toContain('<w:jc w:val="center"/>');
            expect(xml).toMatch(/<w:jc w:val="(right|end)"\/>/);
        }
    });
}
