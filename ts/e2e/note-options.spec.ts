import { expect, test, type Page } from '@playwright/test';
import { choose } from './helpers/combo-pages';
import { boot, ribbonTool, settle } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import { partXml } from './helpers/review';
import { DOCX_MIME } from './helpers/tables';

/* Issue #1339 — References > Notes > Note Options, with real clicks: the format
 * of the numbers, the first one, where the count begins anew. The numbers are
 * read from the mirror, as a screen reader says them; what else a choice does,
 * and that review mode records it: `note_options_tests.rs`. */

const DIGITS = '١, ٢, ٣, ...';

const dialog = (page: Page) =>
    page.getByRole('dialog', { name: 'Footnote and Endnote Options', exact: true });

async function openOptions(page: Page) {
    await (await ribbonTool(page, 'References', 'Note Options')).click();
    await expect(dialog(page)).toBeVisible();
    return dialog(page);
}

async function ok(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'OK', exact: true }).click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
}

/** "word" with a note of each of `kinds`, one behind the other. */
async function noted(page: Page, kinds: string[]): Promise<void> {
    await boot(page);
    await newDocument(page);
    for (const kind of kinds) {
        await page.keyboard.type('word');
        await (await ribbonTool(page, 'References', `Insert ${kind}`)).click();
        const close = page.getByRole('button', { name: `Close ${kind} editing` });
        await expect(close).toBeVisible();
        await page.keyboard.type('note');
        await close.click();
        await expect(close).toHaveCount(0);
        await settle(page);
    }
}

/** The marks in the text. */
const marks = (page: Page) => page.locator('.a11y-mirror [role="doc-noteref"]').allInnerTexts();

test('footnotes count in Arabic digits, from another number and page by page', async ({ page }) => {
    test.setTimeout(90_000);
    await noted(page, ['footnote', 'footnote', 'endnote']);
    expect(await marks(page)).toEqual(['1', '2', 'i']);

    /* A first number that is none stays in the box, with the reason. */
    let options = await openOptions(page);
    await options.getByLabel('Number format').selectOption(DIGITS);
    const start = options.getByLabel('Start at');
    await start.fill('0');
    await options.getByRole('button', { name: 'OK', exact: true }).click();
    await expect(options.getByRole('alert')).toHaveText('Enter a first number from 1 to 16383.');
    await start.fill('5');
    await ok(page);
    await expect.poll(() => marks(page)).toEqual(['٥', '٦', 'i']);

    /* The keys go on into the text, and it is one step. */
    await page.keyboard.type('!');
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await expect.poll(() => marks(page)).toEqual(['1', '2', 'i']);
    await page.keyboard.press('Control+y');
    await expect.poll(() => marks(page)).toEqual(['٥', '٦', 'i']);

    /* A count that begins anew begins with 1. */
    options = await openOptions(page);
    await expect(options.getByLabel('Number format')).toHaveValue(DIGITS);
    await options.getByRole('radio', { name: 'Restart each page' }).click();
    await expect(options.getByLabel('Start at')).toBeDisabled();
    await expect(options.getByLabel('Start at')).toHaveValue('1');
    await ok(page);
    await expect.poll(() => marks(page)).toEqual(['١', '٢', 'i']);

    /* The endnotes have their own, and no count for every page. */
    options = await openOptions(page);
    await options.getByRole('radio', { name: 'Endnotes' }).click();
    await expect(options.getByRole('radio', { name: 'Restart each page' })).toHaveCount(0);
    await options.getByLabel('Number format').selectOption('arabicAbjad');
    await ok(page);
    await expect.poll(() => marks(page)).toEqual(['١', '٢', 'أ']);

    /* The file says it as Word does, and opened again it is the same. */
    const file = await saveFile(page);
    const settings = partXml(file, 'word/settings.xml');
    expect(settings).toContain(`<w:numFmt w:val="custom" w:format="${DIGITS}"/>`);
    expect(settings).toContain('<w:numRestart w:val="eachPage"/>');
    expect(settings).toContain('<w:numFmt w:val="arabicAbjad"/>');
    await openFile(page, { name: 'notes.docx', mimeType: DOCX_MIME, buffer: file });
    expect(await marks(page)).toEqual(['١', '٢', 'أ']);
});

test('one section numbers its notes apart, from inside a note too', async ({ page }) => {
    test.setTimeout(90_000);
    await noted(page, ['footnote']);
    await choose(page, 'Layout', 'Insert break', 'Section Break (Next Page)');
    await page.keyboard.type('word');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await expect(page.getByRole('button', { name: 'Close footnote editing' })).toBeVisible();

    let options = await openOptions(page);
    await expect(options.getByRole('radio', { name: 'Footnotes' })).toBeChecked();
    await expect(options.getByLabel('Apply to')).toHaveValue('Selection');
    await options.getByLabel('Number format').selectOption('upperLetter');
    await options.getByRole('radio', { name: 'Restart each section' }).click();
    await ok(page);
    await page.keyboard.type('inside');
    await expect.poll(() => marks(page)).toEqual(['1', 'A']);
    await expect(page.locator('.a11y-mirror [role="doc-footnote"]').last()).toContainText('inside');

    options = await openOptions(page);
    await options.getByLabel('Apply to').selectOption('WholeDocument');
    await options.getByLabel('Number format').selectOption('chicago');
    await ok(page);
    await expect.poll(() => marks(page)).toEqual(['*', '*']);
});
