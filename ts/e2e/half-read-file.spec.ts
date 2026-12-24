import { test, expect, type Page } from '@playwright/test';
import { answerBoxes, asked, onDisk, textOnDisk, useDisk, written } from './helpers/disk';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { downloaded, openFile } from './helpers/files';
import { replyTo } from './helpers/replies';
import { kindOf, partNames, workbook } from './helpers/word-files';

/* Issue #1209 - a file that could not be read as it is keeps what is missing
 * on the page: no save goes into it. The first one says why, in our own box
 * before the browser's, and makes a new file under another name. Everything
 * goes through the real menu, boxes and keys. */

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const report = (page: Page) => page.locator('.nge-open-warnings');
const alert = (page: Page) => page.locator('.nge-fm__error');
const says = (page: Page) => page.locator('.nge-fm__save');
const nothingRead = (page: Page) => page.getByRole('dialog', { name: 'The file could not be read' });
const partRead = (page: Page) =>
    page.getByRole('dialog', { name: 'Not all of the file could be read' });
const newFile = (page: Page) => page.getByRole('button', { name: 'Save as a new file' });

async function open(page: Page, name: string): Promise<void> {
    await answerBoxes(page, name);
    await replyTo(page, ['OPEN_DOCUMENT'], async () => {
        await page.locator('.nge-fm__trigger').click();
        await page.getByRole('menuitem', { name: /^Open/ }).click();
    });
    await settle(page);
}

async function type(page: Page, text: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.type(text);
    await settle(page);
}

const save = (page: Page) => page.keyboard.press('ControlOrMeta+s');

test('a file that opened empty: Save says why, asks for another name, and leaves it alone', async ({
    page,
}) => {
    const book = Buffer.from(workbook());
    await useDisk(page, { 'Book.docx': book });
    await boot(page);
    await open(page, 'Book.docx');
    expect(await documentText(page)).toBe('');
    await expect(report(page)).toContainText('Nothing in this file could be read');
    await expect(report(page)).toContainText('the file itself was not changed');
    await type(page, 'Mine');

    await save(page);
    await expect(nothingRead(page)).toContainText('Nothing of “Book.docx” could be read');
    await expect(nothingRead(page)).toContainText('The file stays as it is');
    await expect(page.getByRole('button', { name: 'Replace the file' })).toHaveCount(0);
    expect(await asked(page), 'the browser’s box comes behind the answer').toEqual(['open']);
    await page.keyboard.press('Escape');
    await expect(nothingRead(page)).toHaveCount(0);
    await expect(alert(page)).toContainText('The document is not saved, and “Book.docx” is as it was.');

    /* The answer Enter gives: a new file, and Save stays with that one. */
    await answerBoxes(page, 'Book (2).docx');
    await save(page);
    await expect(newFile(page)).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(says(page)).toHaveText('Saved “Book (2).docx”.');
    expect(await asked(page)).toEqual(['open', 'save Book (2).docx']);
    await type(page, 'All ');
    await save(page);
    await expect.poll(() => written(page)).toEqual(['Book (2).docx', 'Book (2).docx']);
    expect(await textOnDisk(page, 'Book (2).docx')).toBe('All Mine');
    const saved = await onDisk(page, 'Book (2).docx');
    expect(kindOf(saved)).toBe('docx');
    expect(partNames(saved).filter((part) => part.startsWith('xl/'))).toEqual([]);
    expect((await onDisk(page, 'Book.docx')).equals(book), 'the workbook, byte for byte').toBe(true);
});

const words = (text: string) => `<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`;
/** Each kind of damage the reader mends by itself. */
const MENDED: Record<string, Uint8Array> = {
    /* A sign no XML has bare. */
    'Bare.docx': storedDocx(documentXml(words('Fish & chips'))),
    /* Words around the document, which no document can hold. */
    'Wrapped.docx': storedDocx(
        documentXml(words('Inside')).replace('<w:document', '<junk>Outside<w:document') + '</junk>',
    ),
    /* The text is sound, another part is not. */
    'Styles.docx': storedDocx(
        documentXml(words('Sound')),
        stylesXml('<w:style w:type="paragraph" w:styleId="A"><w:name w:val="A & B"/></w:style>'),
    ),
};

test('one that was mended on its way in is not saved over either', async ({ page }) => {
    await useDisk(page, MENDED);
    await boot(page);
    for (const [name, bytes] of Object.entries(MENDED)) {
        await open(page, name);
        await expect(report(page), name).toContainText('Some of this file could not be read');
        await type(page, 'x');
        await save(page);
        await expect(partRead(page), name).toContainText(`Some of “${name}” could not be read`);
        const copy = name.replace('.docx', ' (2).docx');
        await answerBoxes(page, copy);
        await newFile(page).click();
        await expect(says(page)).toHaveText(`Saved “${copy}”.`);
        expect((await asked(page)).at(-1)).toBe(`save ${copy}`);
        expect(await textOnDisk(page, copy), name).toMatch(/^x/);
        expect((await onDisk(page, name)).equals(Buffer.from(bytes)), name).toBe(true);
    }
});

test('leaving it: the same question behind Save, and the document stays until it is in a file', async ({
    page,
}) => {
    await useDisk(page, { 'Book.docx': workbook() });
    await boot(page);
    await open(page, 'Book.docx');
    await type(page, 'Mine');
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^New/ }).click();
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(nothingRead(page)).toBeVisible();
    await answerBoxes(page, 'Book (2).docx');
    await newFile(page).click();
    await expect.poll(() => documentText(page)).toBe('');
    expect(await textOnDisk(page, 'Book (2).docx')).toBe('Mine');
    expect(await written(page)).toEqual(['Book (2).docx']);
});

test('where the browser has no boxes, the download has another name', async ({ page }) => {
    await boot(page);
    const buffer = Buffer.from(workbook());
    await openFile(page, { name: 'Book.docx', mimeType: '', buffer });
    await type(page, 'Mine');
    await save(page);
    await expect(nothingRead(page)).toBeVisible();
    const first = await downloaded(page, () => newFile(page).click());
    expect(first.name).toBe('Book (2).docx');
    await type(page, 'All ');
    const second = await downloaded(page, () => save(page));
    expect(second.name, 'said once').toBe('Book (2).docx');
});

test('brought back in another page, it is not called like that file', async ({ page }) => {
    await useDisk(page, { 'Book.docx': workbook() });
    await boot(page);
    page.on('dialog', (d) => void d.accept());
    await open(page, 'Book.docx');
    await type(page, 'Mine');
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await page.getByRole('button', { name: 'Recover', exact: true }).click();
    await expect(page.locator('.nge-docname__name')).toHaveText('Book (2).docx', {
        timeout: 30_000,
    });
    await settle(page);
    expect(await documentText(page)).toBe('Mine');
    await input(page).focus();
    await save(page);
    await expect.poll(() => asked(page)).toEqual(['save Book (2).docx']);
});
