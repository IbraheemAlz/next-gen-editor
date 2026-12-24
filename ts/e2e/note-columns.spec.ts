import { test, expect, type Page } from '@playwright/test';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { boot, openTab, settle } from './helpers/editor';
import { openFile, saveFile } from './helpers/files';
import { block, caretRectsAt, client, openDocx, p } from './helpers/tables';

/* Issue #722 - the footnotes of a page with two columns stand in two columns:
 * the second note beside the first one, and a click in either column edits the
 * note that is there. By mouse and keyboard on the start page. */

const INPUT = 'textarea[data-nge-hidden-input]';
const INCH = 96;
/** The left edge of the second column: A4 with margins of an inch, two columns
 *  half an inch apart. */
const SECOND = 794 / 2 + INCH / 4;

async function pick(page: Page, menu: string, item: RegExp): Promise<void> {
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: menu, exact: true }).click();
    await page.getByRole('menu').locator('button').filter({ hasText: item }).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

const caret = (page: Page): Promise<{ x: number; y: number; h: number }> =>
    page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret')!;
        const { left, top, height } = el.style;
        return { x: parseFloat(left), y: parseFloat(top), h: parseFloat(height) };
    });

/** A footnote at the caret with `text` in it. The caret stays in the note. */
async function addNote(page: Page, text: string): Promise<void> {
    await openTab(page, 'References');
    await page.getByRole('button', { name: 'Insert footnote' }).click();
    await expect(page.getByRole('button', { name: 'Close footnote editing' })).toBeVisible();
    await page.locator(INPUT).focus();
    await page.keyboard.type(text);
    await settle(page);
}

async function closeNote(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'Close footnote editing' }).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

test('two notes under two columns stand beside each other', async ({ page }) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('Some text');
    await settle(page);
    await pick(page, 'Columns', /^Two/);

    await addNote(page, 'first');
    const first = await caret(page);
    expect(first.x).toBeGreaterThan(INCH);
    expect(first.x).toBeLessThan(SECOND);
    await closeNote(page);
    await page.keyboard.press('Control+End');
    await addNote(page, 'second');
    const second = await caret(page);
    expect(second.x).toBeGreaterThan(SECOND);
    /* Beside the first one, which did not move up: the band is as high as it
     * was. */
    expect(second.y).toBeCloseTo(first.y, 0);

    /* A click behind the first note's text, then one behind the second's. */
    const click = async (x: number): Promise<void> => {
        const card = (await page.locator('.editor-page').first().boundingBox())!;
        await page.mouse.click(card.x + x, card.y + first.y + first.h / 2);
        await settle(page);
    };
    await click(first.x + 20);
    expect((await caret(page)).x).toBeCloseTo(first.x, 0);
    await page.keyboard.type(' note');
    await settle(page);
    await click(second.x + 20);
    expect((await caret(page)).x).toBeCloseTo(second.x, 0);
    await page.keyboard.type(' note');
    await settle(page);
    const notes = page.locator('.a11y-mirror > [role="doc-footnote"]');
    await expect(notes.nth(0)).toContainText('first note');
    await expect(notes.nth(1)).toContainText('second note');
});

/* Issue #1056 - the notes of a page stand under all of its columns: a note
 * from the second one takes its room from the first one, too. */
test('a note from the second column shortens both columns', async ({ page }) => {
    const count = 120;
    const lines = Array.from({ length: count }, (_, i) => p(`Line ${i}`)).join('');
    const sect =
        '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
        'w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>' +
        '<w:cols w:num="2" w:space="720"/></w:sectPr>';
    await boot(page);
    await openDocx(page, 'columns.docx', storedDocx(documentXml(lines + sect)));

    /* How many lines the columns of the first page hold, and where they end. */
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const columns = async (): Promise<{ left: number; right: number; foot: number }> => {
        const places = Array.from({ length: count }, (_, i) => ({ steps: block(i) }));
        const first = (await caretRectsAt(page, places)).filter((r) => r.y / dpr < 1123);
        const left = first.filter((r) => r.x / dpr < SECOND - 5).length;
        const foot = Math.max(...first.map((r) => r.y + r.h)) / dpr;
        return { left, right: first.length - left, foot };
    };
    const before = await columns();
    expect(before.left).toBeGreaterThan(20);
    expect(before.right).toBe(before.left);

    const [line] = await caretRectsAt(page, [{ steps: block(before.left + 10) }]);
    const at = await client(page, line!.x + 3, line!.y + line!.h / 2);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    await addNote(page, 'A note with enough words in it for two lines of a column.');
    const note = await caret(page);
    await closeNote(page);
    const after = await columns();
    expect(after.left).toBeLessThan(before.left);
    expect(after.right).toBe(after.left);
    expect(after.foot).toBeLessThan(note.y);
});

/** Text in one column whose footnotes stand in two ("Footnote layout, Columns"
 *  in Word): A4, margins of an inch, two columns half an inch apart. */
const OWN_COLUMNS =
    '<w15:footnoteColumns xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" w:val="2"/>';

const oneColumn = {
    name: 'note-columns.docx',
    mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    buffer: Buffer.from(
        storedDocx(
            documentXml(
                '<w:p><w:r><w:t>Some text</w:t></w:r></w:p>' +
                    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
                    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/>' +
                    `<w:cols w:space="708"/>${OWN_COLUMNS}</w:sectPr>`,
            ),
        ),
    ),
};

test('a file gives its notes columns of their own, and a table in one stays in it', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, oneColumn);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await addNote(page, 'first');
    const first = await caret(page);
    await closeNote(page);
    await page.keyboard.press('Control+End');
    await addNote(page, 'second');
    const second = await caret(page);
    expect(first.x).toBeLessThan(SECOND);
    expect(second.x).toBeGreaterThan(SECOND);
    expect(second.y).toBeCloseTo(first.y, 0);

    /* Back into the first one, behind its text: a table of two columns there is
     * as wide as the note, so its second cell begins in the middle of it. */
    const card = (await page.locator('.editor-page').first().boundingBox())!;
    await page.mouse.click(card.x + first.x + 20, card.y + first.y + first.h / 2);
    await settle(page);
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: 'Insert table' }).click();
    await page.getByRole('menuitem', { name: '2 × 2 table', exact: true }).click();
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Tab');
    await page.keyboard.type('b');
    await settle(page);
    const cell = await caret(page);
    const width = SECOND - INCH / 2 - INCH;
    expect(cell.x).toBeGreaterThan(INCH + width / 2);
    expect(cell.x).toBeLessThan(INCH + (width * 3) / 4);

    /* What the file says about its notes is still there. */
    await openTab(page, 'References');
    await closeNote(page);
    const saved = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(saved).toContain(OWN_COLUMNS);
});
