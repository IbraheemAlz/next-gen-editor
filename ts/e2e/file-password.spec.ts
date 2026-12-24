import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Page } from '@playwright/test';
import { answerBoxes, asked, onDisk, textOnDisk, useDisk, written } from './helpers/disk';
import { buildDoc } from './helpers/doc';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { bootWithoutSnapshots, crash, eventLog, logged } from './helpers/event-log';
import { replyTo } from './helpers/replies';

/* Issues #445 / #446 / #582 - a file with a password keeps it: what is saved is
 * encrypted again, in the file it came from, and a crash changes nothing about
 * that. "Encrypt with password" gives a document one, another one or none.
 * Everything goes through the menu and the keyboard.
 *
 * `encrypted_agile.docx` is AES-256 / SHA-512 x 100 000 with the password
 * `pass` (`crates/format-docx/tests/protection.rs`). */

const SECRET = readFileSync(
    fileURLToPath(new URL('./fixtures/encrypted_agile.docx', import.meta.url)),
);
const TEXT = 'Top secret: the password is pass.';

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const says = (page: Page) => page.locator('.nge-fm__save');
const asksForPassword = (page: Page) => page.getByRole('dialog', { name: 'Password required' });
const encrypts = (page: Page) => page.getByRole('dialog', { name: 'Encrypt Document' });

async function fileMenu(page: Page, item: RegExp): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: item }).click();
}

/** File > Open, and the password when the file asks for one. */
async function open(page: Page, name: string, password: string): Promise<void> {
    await answerBoxes(page, name);
    await fileMenu(page, /^Open/);
    await asksForPassword(page).getByLabel('Document password').fill(password);
    await replyTo(page, ['OPEN_DOCUMENT'], () => page.keyboard.press('Enter'));
    await expect(asksForPassword(page)).toBeHidden();
    await settle(page);
}

/** Type at the start of the document. */
async function type(page: Page, text: string): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.type(text);
    await settle(page);
}

const save = (page: Page) => page.keyboard.press('ControlOrMeta+s');

/** The file is there. The build under test takes a second of processor for the
 *  hash of a password, forty times what a release takes. */
const expectSaved = (page: Page, name: string) =>
    expect(says(page)).toHaveText(`Saved “${name}”.`, { timeout: 30_000 });

/** An encrypted Word file: a compound file, and nothing of `text` in it. */
async function expectEncrypted(page: Page, name: string, text: string): Promise<void> {
    const file = await onDisk(page, name);
    expect(file.subarray(0, 8).toString('hex')).toBe('d0cf11e0a1b11ae1');
    expect(file.includes(Buffer.from('EncryptedPackage', 'utf16le'))).toBe(true);
    expect(file.includes(text)).toBe(false);
    expect(file.includes('PK\u0003\u0004')).toBe(false);
}

test('a file opened with a password is saved into itself, with that password', async ({ page }) => {
    await useDisk(page, { 'Secret.docx': SECRET });
    await boot(page);
    await open(page, 'Secret.docx', 'pass');
    expect(await documentText(page)).toBe(TEXT);
    await type(page, 'One. ');
    await save(page);
    await expectSaved(page, 'Secret.docx');
    expect(await asked(page)).toEqual(['open', 'change Secret.docx?']);
    expect(await written(page)).toEqual(['Secret.docx']);
    await expectEncrypted(page, 'Secret.docx', 'One. ');

    /* The file on the disk opens with the password, and only with it. */
    await fileMenu(page, /^New/);
    await expect.poll(() => documentText(page)).toBe('');
    await answerBoxes(page, 'Secret.docx');
    await fileMenu(page, /^Open/);
    await asksForPassword(page).getByLabel('Document password').fill('Pass');
    await page.keyboard.press('Enter');
    await expect(asksForPassword(page).getByRole('alert')).toContainText('incorrect');
    await asksForPassword(page).getByLabel('Document password').fill('pass');
    await page.keyboard.press('Enter');
    await expect(asksForPassword(page)).toBeHidden();
    await expect.poll(() => documentText(page)).toBe(`One. ${TEXT}`);
});

test('an old .doc with a password opens with it, and the .docx it becomes has it too', async ({
    page,
}) => {
    /* Longer than one 512-byte block of the cipher. */
    const lines = Array.from({ length: 12 }, (_, i) => `Figures of the year ${1997 + i}, أرقام`);
    const paras = lines.map((text) => ({ runs: [{ text }] }));
    const file = buildDoc(paras, undefined, undefined, 'Año 97');
    expect(Buffer.from(file).includes(Buffer.from('Figures', 'utf16le'))).toBe(false);
    await useDisk(page, { 'Old.doc': Buffer.from(file) });
    await boot(page);
    const before = await documentText(page);
    await answerBoxes(page, 'Old.doc', 'Old.docx');
    await fileMenu(page, /^Open/);
    await expect(asksForPassword(page)).toContainText('Old.doc');
    await asksForPassword(page).getByLabel('Document password').fill('año 97');
    await page.keyboard.press('Enter');
    await expect(asksForPassword(page).getByRole('alert')).toContainText('incorrect');
    expect(await documentText(page), 'the document that was open stays').toBe(before);
    await asksForPassword(page).getByLabel('Document password').fill('Año 97');
    await replyTo(page, ['OPEN_DOCUMENT'], () => page.keyboard.press('Enter'));
    await expect(asksForPassword(page)).toBeHidden();
    await settle(page);
    expect(await documentText(page)).toBe(lines.join('\n'));

    await type(page, 'New. ');
    await save(page);
    await expectSaved(page, 'Old.docx');
    await expectEncrypted(page, 'Old.docx', 'Figures');
    expect(await onDisk(page, 'Old.doc')).toEqual(Buffer.from(file));
    await fileMenu(page, /^New/);
    await expect.poll(() => documentText(page)).toBe('');
    await open(page, 'Old.docx', 'Año 97');
    expect(await documentText(page)).toBe(`New. ${lines.join('\n')}`);
});

test('the next document has no password', async ({ page }) => {
    await useDisk(page, { 'Secret.docx': SECRET });
    await boot(page);
    await open(page, 'Secret.docx', 'pass');
    await fileMenu(page, /^New/);
    await expect.poll(() => documentText(page)).toBe('');
    await type(page, 'For everybody');
    await answerBoxes(page, 'Open.docx');
    await save(page);
    await expectSaved(page, 'Open.docx');
    expect((await onDisk(page, 'Open.docx')).subarray(0, 2).toString()).toBe('PK');
});

test('Encrypt with password: a new one, asked twice, and off again', async ({ page }) => {
    await useDisk(page, {
        'Report.docx': storedDocx(documentXml('<w:p><w:r><w:t>The report</w:t></w:r></w:p>')),
    });
    await boot(page);
    await answerBoxes(page, 'Report.docx');
    await replyTo(page, ['OPEN_DOCUMENT'], () => fileMenu(page, /^Open/));
    await settle(page);

    await fileMenu(page, /^Encrypt with password/);
    const box = encrypts(page);
    await expect(box.getByLabel('Password', { exact: true })).toBeFocused();
    await expect(box.getByRole('button', { name: 'OK' })).toBeDisabled();
    await expect(box.getByRole('button', { name: 'Remove password' })).toHaveCount(0);
    await page.keyboard.type('Sesame');
    await page.keyboard.press('Enter');
    await expect(box.getByLabel('Reenter password')).toBeFocused();
    await expect(box.getByRole('alert')).toHaveText('Type the password a second time.');
    await page.keyboard.type('sesame');
    await expect(box.getByRole('alert')).toHaveText('');
    await page.keyboard.press('Enter');
    await expect(box.getByRole('alert')).toHaveText('The passwords do not match.');
    await box.getByLabel('Reenter password').fill('Sesame');
    await page.keyboard.press('Enter');
    await expect(box).toBeHidden();

    /* It counts for the file from the next save on, and that is said: the
     * document has changes now. */
    expect((await onDisk(page, 'Report.docx')).subarray(0, 2).toString()).toBe('PK');
    await fileMenu(page, /^New/);
    await expect(page.getByRole('dialog', { name: 'Save your changes?' })).toBeVisible();
    await page.keyboard.press('Escape');
    await save(page);
    await expectSaved(page, 'Report.docx');
    await expectEncrypted(page, 'Report.docx', 'The report');

    await fileMenu(page, /^New/);
    await expect.poll(() => documentText(page)).toBe('');
    await open(page, 'Report.docx', 'Sesame');
    expect(await documentText(page)).toBe('The report');

    /* Two empty boxes and Enter leave it alone; the button takes it off. */
    await fileMenu(page, /^Encrypt with password… On$/);
    await expect(box.getByLabel('Password', { exact: true })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(box).toBeVisible();
    await box.getByRole('button', { name: 'Remove password' }).click();
    await expect(box).toBeHidden();
    await save(page);
    await expect.poll(() => written(page)).toHaveLength(2);
    expect(await textOnDisk(page, 'Report.docx')).toBe('The report');
});

test('after a reload nobody knows the password: the next save asks for it', async ({ page }) => {
    test.setTimeout(90_000);
    page.on('dialog', (d) => void d.accept());
    await useDisk(page, { 'Secret.docx': SECRET });
    await boot(page);
    await open(page, 'Secret.docx', 'pass');
    await page.locator('.editor-page').first().click({ position: { x: 200, y: 110 } });
    await logged(page, 'Unsaved. '.length, () => type(page, 'Unsaved. '));

    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await page.getByRole('button', { name: 'Recover', exact: true }).click();
    await expect(page.locator('.a11y-mirror')).toContainText('Unsaved.', { timeout: 30_000 });
    expect(await documentText(page)).toBe(`Unsaved. ${TEXT}`);

    /* New asks about the changes, its Save about the password; without one
     * nothing is written and the document stays. */
    const changes = page.getByRole('dialog', { name: 'Save your changes?' });
    const needed = page.getByRole('dialog', { name: 'Password needed' });
    await fileMenu(page, /^New/);
    await changes.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(needed.getByLabel('Password', { exact: true })).toBeFocused();
    await expect(needed, 'by its name (#1258)').toContainText('“Secret.docx” has a password');
    await expect(changes, 'one box at a time').toBeHidden();
    await page.keyboard.press('Escape');
    await expect(needed).toBeHidden();
    await expect(changes.getByRole('alert')).toHaveText(
        'The document is not saved: it needs its password.',
    );
    await expect(changes.getByRole('button', { name: 'Save', exact: true })).toBeFocused();
    expect(await documentText(page)).toBe(`Unsaved. ${TEXT}`);
    expect(await written(page)).toEqual([]);

    await answerBoxes(page, 'Again.docx');
    await changes.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(needed.getByLabel('Password', { exact: true })).toBeFocused();
    await page.keyboard.type('pass');
    await page.keyboard.press('Tab');
    await page.keyboard.type('pass');
    await page.keyboard.press('Enter');
    await expect.poll(() => written(page)).toEqual(['Again.docx']);
    await expect.poll(() => documentText(page), 'and New goes on').toBe('');
    await expectEncrypted(page, 'Again.docx', 'Unsaved');
    await open(page, 'Again.docx', 'pass');
    expect(await documentText(page)).toBe(`Unsaved. ${TEXT}`);
});

test('a password typed as the editor finishes loading stays in its box', async ({ page }) => {
    test.setTimeout(90_000);
    page.on('dialog', (d) => void d.accept());
    await useDisk(page, { 'Secret.docx': SECRET });
    await boot(page);
    await open(page, 'Secret.docx', 'pass');
    await logged(page, 'Unsaved. '.length, () => type(page, 'Unsaved. '));
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);

    /* Ctrl+S is heard on the loading screen, too. When it goes, the editor takes
     * the focus only if nobody has it: the rest of the password would stand in
     * the document. */
    let release = (): void => undefined;
    const held = new Promise<void>((go) => (release = go));
    await page.route('**/fonts/*.ttf', async (route) => {
        await held;
        await route.continue();
    });
    await page.getByRole('button', { name: 'Recover', exact: true }).click();
    const loading = page.locator('.boot-overlay');
    await expect(loading).toBeVisible();
    await expect(page.locator('.a11y-mirror')).toContainText('Unsaved.', { timeout: 30_000 });
    await save(page);
    const box = page
        .getByRole('dialog', { name: 'Password needed' })
        .getByLabel('Password', { exact: true });
    await expect(box).toBeFocused();
    await page.keyboard.type('pa');
    release();
    await expect(loading).toHaveCount(0);
    await settle(page);
    await page.keyboard.type('ss');
    await settle(page);
    expect(await box.evaluate((el) => (el as HTMLInputElement).value.length)).toBe(4);
    expect(await documentText(page)).toBe(`Unsaved. ${TEXT}`);
});

test('a crash before the first snapshot: the document is back, and still has its password', async ({
    page,
}) => {
    await useDisk(page, { 'Secret.docx': SECRET });
    await bootWithoutSnapshots(page);
    await open(page, 'Secret.docx', 'pass');
    await type(page, 'Before the crash. ');
    expect((await eventLog(page)).snapshots).toEqual([]);
    /* From the log alone: the open itself is repeated. */
    expect(await crash(page)).toMatchObject({ restored: false, tailDropped: false });
    expect(await documentText(page)).toBe(`Before the crash. ${TEXT}`);
    await save(page);
    await expectSaved(page, 'Secret.docx');
    await expectEncrypted(page, 'Secret.docx', 'Before the crash');
    await fileMenu(page, /^New/);
    await expect.poll(() => documentText(page)).toBe('');
    await open(page, 'Secret.docx', 'pass');
    expect(await documentText(page)).toBe(`Before the crash. ${TEXT}`);
});
