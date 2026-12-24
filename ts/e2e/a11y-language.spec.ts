/* Issue #1324 — the screen reader's copy says which language its text is in, by
 * the letters: Arabic is not read by an English voice. */
import { expect, test, type Page } from '@playwright/test';
import { answered, boot, ribbonTool } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openDocx, p, tbl } from './helpers/tables';

/** The paragraphs of the copy: their language, and the stretches in another. */
const read = (page: Page) =>
    page.locator('.a11y-mirror p').evaluateAll((all) =>
        all.map((el) => [
            el.getAttribute('lang'),
            ...[...el.querySelectorAll('[lang]')].map((s) => `${s.getAttribute('lang')}: ${s.textContent}`),
        ]),
    );

const RTL = '<w:bidi/>';
const BODY =
    p('Quarterly report') +
    p('افتح ملف report.docx ثم احفظه', RTL) +
    p('Word هو برنامج', RTL) +
    p('The word سلام means peace') +
    p('2026', RTL) +
    p('12.5') +
    tbl([4000], [[p('السعر', RTL)], [p('Price')]]);

test('each paragraph and each stretch of another language is marked', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'two.docx', storedDocx(documentXml(BODY)));
    await expect(page.locator('.a11y-mirror')).toContainText('Price');
    expect(await read(page)).toEqual([
        ['en'],
        ['ar', 'en: report.docx '],
        ['ar', 'en: Word '],
        ['en', 'ar: سلام '],
        ['ar'],
        [null],
        ['ar'],
        ['en'],
    ]);
    /* A key in the paragraph keeps it. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('مرحبا ');
    await answered(page);
    await expect(page.locator('.a11y-mirror p').first()).toHaveText('مرحبا Quarterly report');
    expect((await read(page))[0]).toEqual(['ar', 'en: Quarterly report']);
});

test('what the interface says in the text is in its own language', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'note.docx', storedDocx(documentXml(p('نص عربي', RTL))));
    await expect(page.locator('.a11y-mirror')).toContainText('نص عربي');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+End');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    const mark = page.locator('.a11y-mirror p[lang="ar"] [role="doc-noteref"]');
    await expect(mark).toHaveAccessibleName('Footnote 1');
    await expect(mark).toHaveAttribute('lang', 'en');
});
