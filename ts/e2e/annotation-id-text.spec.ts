import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issue #656 — the writer marked unresolved tracked-change ids (#295) with
 * U+E000 / U+E001 and resolved every such pair in the regenerated parts,
 * text included. Those are ordinary characters (icon fonts start their
 * glyphs there), so a save turned `<w:t>&#xE000;&#xE001;</w:t>` into a
 * number — even a zero-edit save, once a part spelled them — and a lone
 * U+E000 before a tracked change swallowed the markup up to the change's
 * id (an ill-formed part the save refused). The token is now spelled with
 * characters XML cannot carry and read only as an annotation's `w:id`.
 *
 * Everything under test goes through the REAL UI: the File menu's file
 * input opens the package, the hidden textarea takes the keys (the two
 * Private Use characters typed too), the Track button turns review mode on
 * and the File menu's Save downloads the package. Evidence is the
 * downloaded `word/document.xml`. */

const O = '\uE000';
const C = '\uE001';
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const EDITED = `icons ${O}${C} and ${O}12${C} then ${O} lone`;
const CLEAN = `<w:p><w:r><w:t>${O}7${C}</w:t></w:r><w:ins w:id="9" w:author="A"><w:r><w:t>q</w:t></w:r></w:ins></w:p>`;
const BODY =
    `<w:p><w:r><w:t xml:space="preserve">${EDITED}</w:t></w:r>` +
    '<w:ins w:id="3" w:author="A"><w:r><w:t>new</w:t></w:r></w:ins></w:p>' +
    CLEAN +
    '<w:sectPr/>';

/** File → Save, the downloaded package's bytes. */
async function saveViaMenu(page: Page): Promise<Uint8Array> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return new Uint8Array(readFileSync(await (await download).path()));
}

/** Every annotation `w:id` (`<w:ins` / `<w:del`) of `xml`, in order. */
function annotationIds(xml: string): string[] {
    return [...xml.matchAll(/<w:(?:ins|del) [^>]*?w:id="([^"]*)"/g)].map((m) => m[1] ?? '');
}

test('text holding U+E000 / U+E001 saves as text beside tracked changes', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'icons.docx',
        mimeType: DOCX,
        buffer: Buffer.from(storedDocx(documentXml(BODY))),
    });
    const paragraphs = page.locator('.a11y-mirror > p');
    await expect(paragraphs).toHaveCount(2, { timeout: 15_000 });
    await expect(paragraphs.nth(0)).toContainText('icons');

    /* Type at the end of the first paragraph — the two characters
       themselves included — so it regenerates (a KEEP token for its
       `w:id="3"`); then turn Track Changes on and type once more (a FRESH
       token after the lone U+E000). */
    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await page.keyboard.insertText(` ${O}x${C}`);
    const track = page.getByRole('button', { name: 'Track changes', exact: true });
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    await input.focus();
    await page.keyboard.type('Y');
    await expect(paragraphs.nth(0)).toContainText('Y');

    const xml = readZipEntry(await saveViaMenu(page), 'word/document.xml');
    /* The untouched paragraph rides the passthrough byte for byte. */
    expect(xml).toContain(CLEAN);
    /* The edited one keeps every character it spelled, typed ones too. */
    expect(xml).toContain(EDITED);
    expect(xml).toContain(` ${O}x${C}`);
    expect(xml).toMatch(/<w:ins w:id="3" w:author="A"><w:r><w:t>new<\/w:t>/);
    /* No token survives, and the ids are numbers, unique in the part. */
    expect(xml).not.toMatch(/[\u0001\u0002]/);
    const ids = annotationIds(xml);
    expect(ids.length).toBe(3);
    expect(ids.every((id) => /^\d+$/.test(id))).toBe(true);
    expect(new Set(ids).size).toBe(ids.length);
});
