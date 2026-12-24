import { expect, test, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import { decideAll, partXml, reviewRows, setTracking } from './helpers/review';
import { DOCX_MIME } from './helpers/tables';

/* Issue #1340 — a footnote becomes an endnote and an endnote a footnote, with
 * real clicks and keys: from the page menu on the reference and in the note,
 * from the button beside "Close", all at once from the options of the notes.
 * The numbers are read from the mirror, as a screen reader says them. Cells,
 * links, pictures and what a file holds: `note_convert_tests.rs`,
 * `writer_note_tests.rs`. */

test.describe.configure({ timeout: 90_000 });

type Kind = 'footnote' | 'endnote';

const mirror = (page: Page): Locator => page.locator('.a11y-mirror');
const line = (page: Page): Locator => mirror(page).locator('p').first();
/** The marks in the text. */
const marks = (page: Page) => mirror(page).locator('[role="doc-noteref"]').allInnerTexts();
const footnotes = (page: Page): Locator => mirror(page).locator('[role="doc-footnote"]');
const endnotes = (page: Page): Locator => mirror(page).locator('[role="doc-endnotes"] li');
const closing = (page: Page, kind: Kind): Locator =>
    page.getByRole('button', { name: `Close ${kind} editing` });
const menuRow = (page: Page, name: string): Locator =>
    page.getByRole('menu', { name: 'Page menu' }).locator('.nge-menu__item').filter({ hasText: name });

/** "word" with a note of each of `kinds`, one behind the other; what each says
 *  is "note 1", "note 2"… */
async function noted(page: Page, kinds: Kind[]): Promise<void> {
    await boot(page);
    await newDocument(page);
    for (const [i, kind] of kinds.entries()) {
        await page.keyboard.type('word');
        await (await ribbonTool(page, 'References', `Insert ${kind}`)).click();
        await expect(closing(page, kind)).toBeVisible();
        await page.keyboard.type(`note ${i + 1}`);
        await page.keyboard.press('Escape');
        await expect(closing(page, kind)).toHaveCount(0);
        await settle(page);
    }
}

async function pressBesideCaret(page: Page): Promise<void> {
    await settle(page);
    const caret = (await page.locator('.caret').boundingBox())!;
    await page.mouse.click(caret.x - 2, caret.y + caret.height / 2, { button: 'right' });
}

const options = (page: Page): Locator =>
    page.getByRole('dialog', { name: 'Footnote and Endnote Options', exact: true });
const converting = (page: Page): Locator =>
    page.getByRole('dialog', { name: 'Convert Notes', exact: true });

async function openConvert(page: Page): Promise<Locator> {
    await (await ribbonTool(page, 'References', 'Note Options')).click();
    await options(page).getByRole('button', { name: 'Convert…' }).click();
    await expect(options(page)).toHaveCount(0);
    await expect(converting(page)).toBeVisible();
    return converting(page);
}

test('one note: from its reference, from inside it, and back in one step each', async ({ page }) => {
    await noted(page, ['footnote']);
    /* On the reference; the keys go on behind it. */
    await pressBesideCaret(page);
    await menuRow(page, 'Convert to endnote').click();
    await expect.poll(() => marks(page)).toEqual(['i']);
    await expect(footnotes(page)).toHaveCount(0);
    await expect(endnotes(page)).toContainText('note 1');
    await page.keyboard.type('!');
    await expect(line(page)).toHaveText(/^wordi?!$/);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await expect.poll(() => marks(page)).toEqual(['1']);
    await expect(footnotes(page)).toContainText('note 1');

    /* From inside the note, with the button: it stays open as an endnote. */
    await page.keyboard.press('Control+F8');
    await expect(closing(page, 'footnote')).toBeVisible();
    await (await ribbonTool(page, 'References', 'Convert to Endnote')).click();
    await expect(closing(page, 'endnote')).toBeVisible();
    await page.keyboard.type('my ');
    await expect(endnotes(page)).toContainText('my note 1');
    /* And with the keys alone, in the page menu. */
    await page.keyboard.press('Shift+F10');
    await expect(menuRow(page, 'Convert to footnote')).toBeVisible();
    await page.keyboard.press('c');
    await page.keyboard.press('c');
    await menuRow(page, 'Convert to footnote').focus();
    await page.keyboard.press('Enter');
    await expect(closing(page, 'footnote')).toBeVisible();
    await page.keyboard.type('own ');
    await expect(footnotes(page)).toContainText('my own note 1');
    await page.keyboard.press('Escape');
    await expect(closing(page, 'footnote')).toHaveCount(0);
    await page.keyboard.type('?');
    await expect(line(page)).toHaveText(/^word1?\?$/);
});

test('all notes at once: the choices, one step, the saved file', async ({ page }) => {
    await noted(page, ['footnote', 'footnote']);
    /* There is nothing else to convert: the other two are grey. */
    let dialog = await openConvert(page);
    const way = (name: string) => dialog.getByRole('radio', { name });
    await expect(way('Convert all footnotes to endnotes')).toBeChecked();
    await expect(way('Convert all endnotes to footnotes')).toBeDisabled();
    await expect(way('Swap footnotes and endnotes')).toBeDisabled();
    await page.keyboard.press('Enter');
    await expect(converting(page)).toHaveCount(0);
    await expect.poll(() => marks(page)).toEqual(['i', 'ii']);

    /* A footnote more, and the two kinds change places. */
    await page.keyboard.type('word');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await page.keyboard.type('note 3');
    dialog = await openConvert(page);
    await way('Swap footnotes and endnotes').click();
    await dialog.getByRole('button', { name: 'OK', exact: true }).click();
    await expect(converting(page)).toHaveCount(0);
    await expect.poll(() => marks(page)).toEqual(['1', '2', 'i']);
    await expect(closing(page, 'endnote'), 'the open note stays open').toBeVisible();
    await page.keyboard.type('!');
    await expect(endnotes(page)).toHaveText(/note 3!/);

    const file = await saveFile(page);
    const [feet, ends] = ['footnotes', 'endnotes'].map((part) => partXml(file, `word/${part}.xml`));
    for (const words of ['note 1', 'note 2', '"FootnoteText"', '"FootnoteReference"']) {
        expect(feet).toContain(words);
    }
    for (const words of ['note 3!', '"EndnoteText"', '"EndnoteReference"']) {
        expect(ends).toContain(words);
    }
    expect(feet).not.toMatch(/note 3|Endnote|endnote/);
    expect(ends).not.toMatch(/note [12]|Footnote|footnote/);
    await openFile(page, { name: 'notes.docx', mimeType: DOCX_MIME, buffer: file });
    await expect.poll(() => marks(page)).toEqual(['1', '2', 'i']);
    await expect(footnotes(page)).toHaveText([/note 1/, /note 2/]);
});

test('a text without notes has none to convert', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('word');
    await (await ribbonTool(page, 'References', 'Note Options')).click();
    const button = options(page).getByRole('button', { name: 'Convert…' });
    await expect(button).toBeDisabled();
    await expect(button).toHaveAttribute('title', 'There are no notes in this document');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Shift+F10');
    await expect(menuRow(page, 'Cut')).toBeVisible();
    await expect(menuRow(page, 'Convert to')).toHaveCount(0);
});

test('while changes are recorded it is one to decide', async ({ page }) => {
    await noted(page, ['footnote']);
    await setTracking(page, true);
    await pressBesideCaret(page);
    await menuRow(page, 'Convert to endnote').click();
    await expect.poll(() => marks(page)).toEqual(['1', 'i']);
    await expect(reviewRows(page)).toHaveCount(1);
    await decideAll(page, 'Reject');
    await expect.poll(() => marks(page)).toEqual(['1']);
    await expect(endnotes(page)).toHaveCount(0);
    await page.keyboard.press('Control+z');
    await expect.poll(() => marks(page)).toEqual(['1', 'i']);
    await decideAll(page, 'Accept');
    await expect.poll(() => marks(page)).toEqual(['i']);
    await expect(endnotes(page)).toContainText('note 1');
    await expect(footnotes(page)).toHaveCount(0);
});
