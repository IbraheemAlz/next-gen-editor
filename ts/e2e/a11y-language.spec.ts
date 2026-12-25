/* Issue #1324 — the screen reader's copy says which language its text is in, by
 * the letters: Arabic is not read by an English voice. Issue #1362 — and by the
 * file, where that names another one for the same letters: French, Persian. */
import { expect, test, type Page } from '@playwright/test';
import { para, run } from './helpers/combo';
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
        /* The empty line behind the table (issue #1452). */
        [null],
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

test('French, Persian and a language that is chosen are marked', async ({ page }) => {
    const said = (text: string, names: string): string => run(text, `<w:lang ${names}/>`);
    const french = 'w:val="fr-FR"';
    await boot(page);
    const body =
        para(said('Il dit ', french) + said('hello', 'w:val="en-GB"') + said(' à Paris', french)) +
        para(said('سلام دنیا', 'w:bidi="fa-IR"'), RTL) +
        /* A name for other letters than these: many a file has it. */
        para(said('مرحبا', 'w:val="en-US" w:bidi="en-US"'), RTL) +
        para('Αθήνα') +
        para('one two three');
    await openDocx(page, 'french.docx', storedDocx(documentXml(body)));
    await expect(page.locator('.a11y-mirror')).toContainText('three');
    const four = [['fr', 'en: hello'], ['fa'], ['ar'], ['el']];
    expect(await read(page)).toEqual([...four, ['en']]);

    /* The status bar's list, and Undo. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Control+Shift+ArrowLeft');
    await answered(page);
    await page.getByRole('combobox', { name: 'Language' }).selectOption('de-DE');
    await expect.poll(() => read(page)).toEqual([...four, ['en', 'de: three']]);
    await page.keyboard.press('Control+z');
    await expect.poll(() => read(page)).toEqual([...four, ['en']]);
});
