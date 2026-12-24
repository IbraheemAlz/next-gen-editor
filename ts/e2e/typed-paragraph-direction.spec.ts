import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { openFile } from './helpers/files';

/* Issue #731 — a paragraph's direction is a PROPERTY (`<w:bidi>`), never
 * inferred from its text when it is read or laid out. Word for the web
 * (the behaviour reference) shows a paragraph whose style chain declares
 * no `<w:bidi>` left to right whatever script it holds; ours laid the
 * issue's Arabic paragraph out right to left because the direction fell
 * back to the paragraph's FIRST STRONG character at render time.
 *
 * Auto-direction is now a WRITE-time decision: Arabic typed into an EMPTY
 * paragraph with no direction of its own makes it explicitly RTL, so the
 * saved package carries `<w:bidi/>` (and Word shows the same paragraph).
 * That typing half is the owner's decision (2026-12-23, Google Docs'
 * behaviour for Arabic typists; Word for the web would keep it LTR).
 *
 * Everything the behaviour depends on goes through the REAL UI: the File
 * menu's file input opens the package; the hidden textarea takes Enter
 * and the typed text. Evidence is DOM-only (the a11y mirror's `dir`),
 * valid under headless Chrome; the saved `document.xml` is read back
 * through `SAVE_DOCX` (an observation, not the behaviour). */

const SECT =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" ' +
    'w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

/** The paragraph of the issue, as Word for the web saved it. */
const ISSUE_TEXT = 'مرحبا بالعالم هذا نص عربي 123';
const ISSUE_PARAGRAPH =
    '<w:p><w:pPr><w:pStyle w:val="Normal"/></w:pPr>' +
    `<w:r><w:rPr><w:rtl w:val="1"/></w:rPr><w:t>${ISSUE_TEXT}</w:t></w:r></w:p>`;

const mirrorDirs = (page: Page): Promise<Array<string | null>> =>
    page
        .locator('.a11y-mirror > p')
        .evaluateAll((els) => els.map((el) => el.getAttribute('dir')));

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

test('Arabic typed into a new paragraph makes it RTL, and the save carries <w:bidi/>', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    const paragraphs = page.locator('.a11y-mirror > p');
    await expect(paragraphs).toHaveCount(1);

    /* The seed paragraph is Latin-first; Enter at its end opens an empty
       LTR paragraph (the document default). */
    await input(page).focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await expect(paragraphs).toHaveCount(2);
    await settle(page);
    expect(await mirrorDirs(page)).toEqual(['ltr', 'ltr']);

    /* Arabic typed into it: the paragraph becomes right to left. */
    await page.keyboard.type('مرحبا بالعالم');
    await expect(paragraphs.nth(1)).toHaveText('مرحبا بالعالم');
    await expect(paragraphs.nth(1)).toHaveAttribute('dir', 'rtl');
    await expect(paragraphs.nth(0)).toHaveAttribute('dir', 'ltr');

    /* Enter after the RTL paragraph keeps RTL, and Latin typed there does
       not flip it back. */
    await page.keyboard.press('Enter');
    await page.keyboard.type('Latin');
    await expect(paragraphs.nth(2)).toHaveText('Latin');
    expect(await mirrorDirs(page)).toEqual(['ltr', 'rtl', 'rtl']);

    /* The direction is in the model, so the saved package says so. */
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(saved, 'SAVE_DOCX answered DOCUMENT_SAVED').not.toBeNull();
    const xml = readZipEntry(new Uint8Array(saved!), 'word/document.xml');
    const paragraphXml = xml.split('</w:p>');
    /* The start page's own Arabic is a run of the first paragraph (#852). */
    const typed = paragraphXml.findLast((p) => p.includes('>مرحبا بالعالم</w:t>'));
    expect(typed, xml).toContain('<w:bidi/>');
    const seed = paragraphXml.find((p) => p.includes('>Hello world '));
    expect(seed, xml).not.toContain('<w:bidi');
});

test('a Word paragraph without <w:bidi> opens LTR through File -> Open, whatever its script', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);

    await openFile(page, {
        name: 'issue-731.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(storedDocx(documentXml(ISSUE_PARAGRAPH + SECT))),
    });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain(ISSUE_TEXT);

    const paragraphs = page.locator('.a11y-mirror > p');
    await expect(paragraphs).toHaveCount(1);
    await expect(paragraphs.nth(0)).toHaveText(ISSUE_TEXT);
    /* The #731 bug: 'rtl' (first strong character). */
    await expect(paragraphs.nth(0)).toHaveAttribute('dir', 'ltr');

    /* A paragraph that already holds text is never auto-flipped by
       typing into it. (`documentText` selected everything; collapse.) */
    await input(page).focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.type(' نص');
    await expect(paragraphs.nth(0)).toHaveText(`${ISSUE_TEXT} نص`);
    await settle(page);
    await expect(paragraphs.nth(0)).toHaveAttribute('dir', 'ltr');
});
