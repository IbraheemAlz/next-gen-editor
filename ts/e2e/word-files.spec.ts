import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { answerBoxes, asked, onDisk, textOnDisk, useDisk, written } from './helpers/disk';
import { readZipEntry } from './helpers/docx';
import { downloaded, openFile } from './helpers/files';
import { replyTo } from './helpers/replies';
import { kindOf, MACROS, partNames, wordFile, workbook } from './helpers/word-files';

/* Issues #1193 and #1197 - the saved file is what it was: a template, a file
 * with macros, a signed contract. And one that could not be read as written is
 * not saved over. Everything goes through the real menu, boxes and keys. */

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const says = (page: Page) => page.locator('.nge-fm__save');
/** What is said of the file that was opened, and of the one that was saved. */
const opened = (page: Page) => page.locator('.nge-open-warnings');
const left = (page: Page) => page.locator('.nge-recovery-banner [data-kind="save-notes"]');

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

/** Ctrl+S, until the file is on the disk. */
async function save(page: Page, name: string): Promise<Buffer> {
    const before = (await written(page)).length;
    await page.keyboard.press('ControlOrMeta+s');
    await expect.poll(async () => (await written(page)).slice(before)).toEqual([name]);
    return onDisk(page, name);
}

async function saveAs(page: Page, name: string): Promise<Buffer> {
    await answerBoxes(page, name);
    await page.keyboard.press('F12');
    await expect(says(page)).toHaveText(`Saved “${name}”.`);
    return onDisk(page, name);
}

const unsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges as boolean);

test('a template is saved as a template, until it gets another name', async ({ page }) => {
    await useDisk(page, { 'Letter.dotx': wordFile('dotx', 'Dear reader') });
    await boot(page);
    await open(page, 'Letter.dotx');
    expect(await documentText(page)).toBe('Dear reader');
    await expect(opened(page), 'nothing to say about it').toHaveCount(0);
    await type(page, 'Oh, ');
    expect(kindOf(await save(page, 'Letter.dotx'))).toBe('dotx');
    expect(await textOnDisk(page, 'Letter.dotx')).toBe('Oh, Dear reader');
    await expect.poll(() => unsaved(page)).toBe(false);
    expect(await asked(page)).toEqual(['open', 'change Letter.dotx?']);

    expect(kindOf(await saveAs(page, 'Letter.docx'))).toBe('docx');
    expect((await asked(page)).at(-1), 'the box starts with what it is').toBe('save Letter.dotx');
    await type(page, 'My ');
    expect(kindOf(await save(page, 'Letter.docx'))).toBe('docx');
    expect(await textOnDisk(page, 'Letter.dotx'), 'the template is left alone').toBe('Oh, Dear reader');
});

test('macros stay in their file, and a file that cannot have them says so once', async ({ page }) => {
    await useDisk(page, { 'Orders.docm': wordFile('docm', 'Orders') });
    await boot(page);
    await open(page, 'Orders.docm');
    await expect(opened(page)).toContainText(
        'This document has macrosThey stay in the file. They do not run here.',
    );
    await type(page, 'My ');
    const saved = await save(page, 'Orders.docm');
    expect(kindOf(saved)).toBe('docm');
    expect(readZipEntry(saved, 'word/vbaProject.bin')).toBe(MACROS);
    await expect(left(page)).toHaveCount(0);

    const copy = await saveAs(page, 'Orders.docx');
    expect(kindOf(copy)).toBe('docx');
    expect(partNames(copy)).not.toContain('word/vbaProject.bin');
    await expect(left(page)).toContainText('The macros are not in the saved copy.');
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await type(page, 'Two ');
    await save(page, 'Orders.docx');
    await expect(says(page)).toHaveText('Saved “Orders.docx”.');
    await expect(left(page), 'heard once').toHaveCount(0);
});

test('a signature stays until something is changed, and the user is told', async ({ page }) => {
    await useDisk(page, { 'Contract.docx': wordFile('docx', 'We agree', true) });
    await boot(page);
    const source = partNames(wordFile('docx', 'We agree', true)).sort();
    await open(page, 'Contract.docx');
    await expect(opened(page)).toContainText(
        'This document is digitally signedSaving a change removes the signature.',
    );
    expect(partNames(await save(page, 'Contract.docx')).sort()).toEqual(source);
    await expect(left(page)).toHaveCount(0);

    await type(page, 'Not ');
    const changed = await save(page, 'Contract.docx');
    expect(partNames(changed).filter((name) => name.startsWith('_xmlsignatures/'))).toEqual([]);
    expect(readZipEntry(changed, '_rels/.rels')).not.toContain('digital-signature');
    await expect(left(page)).toContainText(
        'The digital signature was removed because the document was changed.',
    );
    await expect(opened(page), 'no longer true').toHaveCount(0);

    for (let i = 0; i < 4; i++) await page.keyboard.press('ControlOrMeta+z');
    await expect.poll(() => documentText(page)).toBe('We agree');
    expect(partNames(await save(page, 'Contract.docx')).sort()).toEqual(source);
});

test('a file that could not be read as written is not saved over', async ({ page }) => {
    const book = workbook();
    await useDisk(page, { 'Book.docx': book });
    await boot(page);
    await open(page, 'Book.docx');
    await expect(opened(page)).toContainText('Opened with 1 issue');
    await type(page, 'x');
    await page.keyboard.press('ControlOrMeta+s');
    await expect(page.locator('.nge-fm__error')).toContainText('you chose no place for it');
    expect(await asked(page)).toEqual(['open', 'save Book.docx']);
    expect((await onDisk(page, 'Book.docx')).equals(Buffer.from(book))).toBe(true);
});

test('where the browser has no boxes, a template is downloaded as one', async ({ page }) => {
    await boot(page);
    const buffer = Buffer.from(wordFile('dotx', 'Dear reader'));
    await openFile(page, { name: 'Letter.dotx', mimeType: '', buffer });
    await type(page, 'Oh, ');
    const { name, bytes } = await downloaded(page, () => page.keyboard.press('ControlOrMeta+s'));
    expect(name).toBe('Letter.dotx');
    expect(kindOf(bytes)).toBe('dotx');
    await expect.poll(() => unsaved(page)).toBe(false);
});
