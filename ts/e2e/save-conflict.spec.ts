import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import {
    answerBoxes,
    asked,
    files,
    readFile,
    removeFile,
    textInFile,
    useRealFiles,
    writeFile,
} from './helpers/real-files';
import { replyTo } from './helpers/replies';

/* Issue #1058 - Save never replaces, without a question, a file that Word, a
 * sync client or another tab changed since it was opened or saved here. The
 * files are real ones of the browser (`helpers/real-files.ts`); everything goes
 * through the menu and the keyboard, `__engineClient` is only read. */

const docx = (text: string) =>
    storedDocx(documentXml(`<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`));

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const dialogs = (page: Page) => page.getByRole('dialog');
const changed = (page: Page) =>
    page.getByRole('dialog', { name: 'The file was changed elsewhere' });
const gone = (page: Page) => page.getByRole('dialog', { name: 'The file is no longer there' });
const leaving = (page: Page) => page.getByRole('dialog', { name: 'Save your changes?' });
const button = (page: Page, name: string) => dialogs(page).getByRole('button', { name, exact: true });
const alert = (page: Page) => page.locator('.nge-fm__error');
const says = (page: Page) => page.locator('.nge-fm__save');

async function fileMenu(page: Page, item: RegExp): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: item }).click();
}

async function open(page: Page, name: string): Promise<void> {
    await answerBoxes(page, name);
    await replyTo(page, ['OPEN_DOCUMENT'], () => fileMenu(page, /^Open/));
    await settle(page);
}

/** A page with a file of this text open. */
async function opened(page: Page, text = 'The report', name = 'Report.docx'): Promise<void> {
    await useRealFiles(page);
    await boot(page);
    await writeFile(page, name, docx(text));
    await open(page, name);
}

/** Type at the start of the document. */
async function type(page: Page, text: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.type(text);
    await settle(page);
}

const save = (page: Page) => page.keyboard.press('ControlOrMeta+s');

/** Ctrl+S of something typed that ends in a written file, without a question. */
async function saveQuietly(page: Page, name = 'Report.docx'): Promise<void> {
    await save(page);
    await expect.poll(() => unsaved(page)).toBe(false);
    await expect(says(page)).toHaveText(`Saved “${name}”.`);
    await expect(dialogs(page)).toHaveCount(0);
}

const unsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges as boolean);

test('a file that was changed elsewhere: asked first, and a copy keeps both', async ({ page }) => {
    await opened(page);
    await type(page, 'Mine. ');
    await writeFile(page, 'Report.docx', docx('From Word'));
    await save(page);
    await expect(changed(page)).toContainText('changed “Report.docx” since you opened or last saved');
    expect(await textInFile(page, 'Report.docx'), 'not before the answer').toBe('From Word');

    /* Escape is Cancel: nothing is written, and the document has the focus. */
    await page.keyboard.press('Escape');
    await expect(dialogs(page)).toHaveCount(0);
    await expect(alert(page)).toContainText('“Report.docx” stays as it was changed elsewhere');
    expect(await unsaved(page)).toBe(true);
    await page.keyboard.type('More. ');
    await settle(page);
    expect(await textInFile(page, 'Report.docx')).toBe('From Word');

    /* The copy is what Enter chooses. */
    await answerBoxes(page, 'Report (2).docx');
    await save(page);
    await expect(button(page, 'Save a copy…')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(says(page)).toHaveText('Saved “Report (2).docx”.');
    expect(await asked(page)).toEqual(['open', 'save Report (2).docx beside Report.docx']);
    expect(await textInFile(page, 'Report (2).docx')).toBe('Mine. More. The report');
    expect(await textInFile(page, 'Report.docx')).toBe('From Word');
    expect(await unsaved(page)).toBe(false);

    /* It is the document's file from now on. */
    await type(page, 'Again. ');
    await saveQuietly(page, 'Report (2).docx');
    expect(await textInFile(page, 'Report (2).docx')).toBe('Again. Mine. More. The report');
    expect(await textInFile(page, 'Report.docx')).toBe('From Word');
});

test('Replace: written, and asked about once per change', async ({ page }) => {
    await opened(page);
    await type(page, '1 ');
    await writeFile(page, 'Report.docx', docx('From Word'));
    await fileMenu(page, /^Save Ctrl/);
    await button(page, 'Replace the file').click();
    await expect(says(page)).toHaveText('Saved “Report.docx”.');
    expect(await textInFile(page, 'Report.docx')).toBe('1 The report');

    for (const more of ['2 ', '3 ']) {
        await type(page, more);
        await saveQuietly(page);
    }
    expect(await textInFile(page, 'Report.docx')).toBe('3 2 1 The report');

    /* The next change is another question. */
    await type(page, '4 ');
    await writeFile(page, 'Report.docx', docx('Word again'));
    await save(page);
    await expect(changed(page)).toBeVisible();
    await button(page, 'Cancel').click();
    expect(await textInFile(page, 'Report.docx')).toBe('Word again');
});

test('nobody changed it: no question, not after a sync client touched it either', async ({ page }) => {
    await opened(page);
    for (const more of ['1 ', '2 ']) {
        await type(page, more);
        await saveQuietly(page);
    }
    /* The same content with a new time stamp. */
    await writeFile(page, 'Report.docx', await readFile(page, 'Report.docx'));
    await type(page, '3 ');
    await saveQuietly(page);
    expect(await textInFile(page, 'Report.docx')).toBe('3 2 1 The report');
    expect(await asked(page)).toEqual(['open']);
});

test('New, then Save: one question at a time, and the document stays until it is saved', async ({
    page,
}) => {
    await opened(page);
    await type(page, 'Mine. ');
    await writeFile(page, 'Report.docx', docx('From Word'));
    await fileMenu(page, /^New/);
    await expect(leaving(page)).toBeVisible();
    await button(page, 'Save').click();
    await expect(changed(page)).toBeVisible();
    await expect(dialogs(page), 'the first question waits').toHaveCount(1);
    await expect(button(page, 'Save a copy…')).toBeFocused();

    await page.keyboard.press('Escape');
    await expect(leaving(page)).toContainText('“Report.docx” stays as it was changed elsewhere');
    await expect(dialogs(page)).toHaveCount(1);
    await expect(button(page, 'Save'), 'the keyboard is in the box that is open').toBeFocused();
    await expect(button(page, 'Save as…')).toBeVisible();
    expect(await documentText(page)).toBe('Mine. The report');

    await button(page, 'Save').click();
    await button(page, 'Replace the file').click();
    await expect.poll(() => documentText(page)).toBe('');
    await expect(dialogs(page)).toHaveCount(0);
    expect(await textInFile(page, 'Report.docx')).toBe('Mine. The report');
    await expect(input(page)).toBeFocused();
});

test('Close, then Save a copy: the copy is written, then the document closes', async ({ page }) => {
    await opened(page);
    await type(page, 'Mine. ');
    await writeFile(page, 'Report.docx', docx('From Word'));
    await answerBoxes(page, 'Copy.docx');
    await fileMenu(page, /^Close/);
    await button(page, 'Save').click();
    await button(page, 'Save a copy…').click();
    await expect.poll(() => documentText(page)).toBe('');
    expect(await textInFile(page, 'Copy.docx')).toBe('Mine. The report');
    expect(await textInFile(page, 'Report.docx')).toBe('From Word');
});

test('a file that was renamed or deleted: another place, or the old one again', async ({ page }) => {
    await opened(page);
    await type(page, 'Mine. ');
    /* Renamed: the same content under another name. */
    await writeFile(page, 'Renamed.docx', await readFile(page, 'Report.docx'));
    await removeFile(page, 'Report.docx');
    await save(page);
    await expect(gone(page)).toContainText('“Report.docx” was moved, renamed or deleted');
    expect(await files(page)).toEqual(['Renamed.docx']);
    await page.keyboard.press('Escape');
    await expect(alert(page)).toContainText('“Report.docx” is gone');
    expect(await unsaved(page)).toBe(true);
    expect(await files(page), 'nothing comes back by itself').toEqual(['Renamed.docx']);

    await answerBoxes(page, 'Elsewhere.docx');
    await save(page);
    await button(page, 'Save as…').click();
    await expect(says(page)).toHaveText('Saved “Elsewhere.docx”.');
    expect((await asked(page)).at(-1)).toBe('save Report.docx beside Report.docx');

    await removeFile(page, 'Elsewhere.docx');
    await type(page, 'More. ');
    await save(page);
    await button(page, 'Save it there again').click();
    await expect.poll(() => files(page)).toEqual(['Elsewhere.docx', 'Renamed.docx']);
    expect(await textInFile(page, 'Elsewhere.docx')).toBe('More. Mine. The report');
    await type(page, 'And ');
    await saveQuietly(page, 'Elsewhere.docx');
    expect(await textInFile(page, 'Renamed.docx')).toBe('The report');
});

test('a write that breaks off half way: the file is as it was, the document unsaved', async ({
    page,
}) => {
    await opened(page);
    await type(page, 'Mine. ');
    /* The browser's own stream takes half of the bytes; then the disk is full. */
    await page.evaluate(() => {
        const stream = FileSystemWritableFileStream.prototype;
        const { write } = stream;
        stream.write = async function (data) {
            stream.write = write;
            const bytes = data as Uint8Array<ArrayBuffer>;
            await write.call(this, bytes.slice(0, bytes.length / 2));
            throw new DOMException('fake: full', 'QuotaExceededError');
        };
    });
    await save(page);
    await expect(alert(page)).toContainText('“Report.docx” could not be saved: the disk is full');
    expect(await textInFile(page, 'Report.docx')).toBe('The report');
    expect(await unsaved(page)).toBe(true);
    await fileMenu(page, /^New/);
    await expect(leaving(page)).toBeVisible();
    await button(page, 'Cancel').click();

    await saveQuietly(page);
    expect(await textInFile(page, 'Report.docx')).toBe('Mine. The report');
});

test('the same file in two tabs: both are told, and neither replaces the other unasked', async ({
    context,
    page: first,
}) => {
    const notice = (page: Page) => page.locator('[data-kind="open-elsewhere"]');
    await opened(first);
    const second = await context.newPage();
    await useRealFiles(second);
    await boot(second);
    await writeFile(second, 'Other.docx', docx('Another one'));
    await open(second, 'Other.docx');
    await expect(notice(second)).toHaveCount(0);

    await open(second, 'Report.docx');
    await expect(notice(second)).toContainText('“Report.docx” is also open in another tab.');
    await expect(notice(first)).toHaveCount(1);

    /* Both type and save. */
    await first.bringToFront();
    await type(first, 'First. ');
    await saveQuietly(first);
    await second.bringToFront();
    await type(second, 'Second. ');
    await save(second);
    await expect(changed(second)).toBeVisible();
    await answerBoxes(second, 'Second.docx');
    await button(second, 'Save a copy…').click();
    await expect(says(second)).toHaveText('Saved “Second.docx”.');
    expect(await textInFile(second, 'Report.docx')).toBe('First. The report');
    expect(await textInFile(second, 'Second.docx')).toBe('Second. The report');

    /* The second one has a file of its own now. */
    await expect(notice(second)).toHaveCount(0);
    await expect(notice(first)).toHaveCount(0);

    /* Told again, and dismissed for as long as it lasts. */
    await open(second, 'Report.docx');
    await expect(notice(second)).toHaveCount(1);
    await second.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(notice(second)).toHaveCount(0);
    await expect(notice(first)).toHaveCount(1);
    await second.close();
    await expect(notice(first), 'a closed tab has it no more').toHaveCount(0);
});
