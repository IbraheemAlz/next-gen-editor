import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { crash, eventLog } from './helpers/event-log';
import { openFile, saveFile } from './helpers/files';
import { expectNoMessage, toast } from './helpers/messages';
import { replyTo } from './helpers/replies';

/* Issues #447 / #1343 - Review > Restrict Editing, with the mouse and the
 * keyboard: a document is protected here, held to it here and in the file, and
 * whoever knows the password ends that. The hashes are checked against another
 * program's in `protection_password.rs` and `protection_commands_tests.rs`. */

const PASSWORD = 'Sesame 7';
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const badge = (page: Page) => page.locator('.nge-protection');
const box = (page: Page) => page.getByRole('dialog', { name: 'Restrict Editing' });
const button = (page: Page, name: string) => box(page).getByRole('button', { name });
const settings = (file: Uint8Array) => readZipEntry(file, 'word/settings.xml');

const picked = (buffer: Buffer) => ({ name: 'Report.docx', mimeType: DOCX, buffer });

async function report(page: Page): Promise<void> {
    await boot(page);
    const body = '<w:p><w:r><w:t>The report</w:t></w:r></w:p>';
    await openFile(page, picked(Buffer.from(storedDocx(documentXml(body)))));
}

async function type(page: Page, text: string): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await page.keyboard.type(text);
    await settle(page);
}

/** Review > Restrict Editing > `kind`, with a password. */
async function protect(page: Page, kind: string, password?: string): Promise<void> {
    await (await ribbonTool(page, 'Review', 'Restrict Editing')).click();
    await box(page).getByRole('radio', { name: kind }).check();
    if (password !== undefined) {
        await box(page).getByLabel('Password (optional)').fill(password);
        await box(page).getByLabel('Reenter password').fill(password);
    }
    await replyTo(page, ['PROTECT_DOCUMENT'], () => button(page, 'Start protection').click());
    await expect(box(page)).toBeHidden();
    await settle(page);
}

/** The badge and Enter, up to the question for the password. */
async function askToStop(page: Page): Promise<void> {
    await badge(page).click();
    await expect(button(page, 'Stop protection')).toBeFocused();
    await replyTo(page, ['STOP_PROTECTION'], () => page.keyboard.press('Enter'));
    await expect(box(page).getByLabel('Password')).toBeFocused();
}

/** `text` and Enter, up to the answer: a hash takes as long as it takes. */
async function tryPassword(page: Page, text: string): Promise<void> {
    await page.keyboard.type(text);
    await replyTo(page, ['STOP_PROTECTION'], () => page.keyboard.press('Enter'));
}

/** Every row of this tab's journal, as text. */
async function journal(page: Page): Promise<string> {
    await eventLog(page);
    return page.evaluate(
        () =>
            new Promise<string>((resolve, reject) => {
                const tab = JSON.parse(sessionStorage.getItem('nge.tab') ?? '{}') as { db?: string };
                const open = indexedDB.open(tab.db ?? 'engine-log');
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const rows = open.result.transaction('commands').objectStore('commands').getAll();
                    rows.onsuccess = () => {
                        open.result.close();
                        resolve(JSON.stringify(rows.result));
                    };
                };
            }),
    );
}

test('a document is protected here with a password, and the password ends it', async ({ page }) => {
    await report(page);
    await type(page, 'Mine. ');
    await expect(badge(page)).toHaveCount(0);

    /* The two have to be the same. */
    await (await ribbonTool(page, 'Review', 'Restrict Editing')).click();
    await expect(box(page).getByRole('radio', { name: 'No changes (read only)' })).toBeChecked();
    await box(page).getByLabel('Password (optional)').fill(PASSWORD);
    await page.keyboard.press('Enter');
    await expect(box(page).getByRole('alert')).toHaveText('Type the password a second time.');
    await expect(box(page).getByLabel('Reenter password')).toBeFocused();
    await page.keyboard.type('sesame 7');
    await page.keyboard.press('Enter');
    await expect(box(page).getByRole('alert')).toHaveText('The passwords do not match.');
    await page.keyboard.press('Escape');
    await expect(box(page)).toBeHidden();

    await protect(page, 'No changes (read only)', PASSWORD);
    await expect(badge(page)).toHaveText('Read-only');
    const text = await documentText(page);
    expect(text).toContain('Mine. The report');
    await type(page, 'x');
    await expect(toast(page)).toContainText('This document is protected (read-only)');
    /* Nor is there a way around it. */
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await documentText(page)).toBe(text);

    /* The file says it, and holds whoever opens it to it. */
    const file = await saveFile(page);
    expect(settings(file)).toMatch(
        /<w:documentProtection w:edit="readOnly" w:enforcement="1" [^>]*w:cryptAlgorithmSid="14" w:cryptSpinCount="100000" w:hash="[^"]{88}" w:salt="[^"]{24}"\/>/,
    );
    await openFile(page, picked(file));
    await expect(badge(page)).toHaveText('Read-only');

    await askToStop(page);
    await expect(box(page).getByRole('alert')).toBeEmpty();
    await tryPassword(page, 'sesame 7');
    await expect(box(page).getByRole('alert')).toHaveText('That password is incorrect. Try again.');
    await expectNoMessage(page.locator('.nge-fm__error'));
    await tryPassword(page, PASSWORD);
    await expect(box(page)).toBeHidden();
    await expect(badge(page)).toHaveCount(0);
    await type(page, 'Free. ');
    expect(await documentText(page)).toContain('Free. Mine. The report');
    expect(settings(await saveFile(page))).not.toContain('documentProtection');
});

test('a crash changes nothing about it, and no password is stored', async ({ page }) => {
    await report(page);
    await protect(page, 'Comments only', PASSWORD);
    /* Nothing is lost, so the banner about a crash has nothing to say. */
    const whole = { tailDropped: false, refusedCommands: 0, layoutDependentCommands: 0 };
    expect(await crash(page)).toMatchObject(whole);
    await expect(badge(page)).toHaveText('Comments only');
    await askToStop(page);
    await tryPassword(page, 'Sesam');
    await expect(box(page).getByRole('alert')).toContainText('incorrect');
    await tryPassword(page, PASSWORD);
    await expect(badge(page)).toHaveCount(0);
    await type(page, 'After. ');
    expect(await journal(page)).not.toContain('Sesam');
    expect(await crash(page)).toMatchObject(whole);
    await expect(badge(page)).toHaveCount(0);
    expect(await documentText(page)).toContain('After. The report');
});

test('without a password one click ends it', async ({ page }) => {
    await report(page);
    await protect(page, 'Filling in forms');
    await expect(badge(page)).toHaveText('Filling in forms');
    /* The button on the ribbon is the other door. */
    await (await ribbonTool(page, 'Review', 'Restrict Editing')).click();
    await expect(box(page)).toContainText('only its form fields and content controls');
    await replyTo(page, ['STOP_PROTECTION'], () => button(page, 'Stop protection').click());
    await expect(box(page)).toBeHidden();
    await expect(badge(page)).toHaveCount(0);
});

test('a double click on the margin puts no header into a protected document', async ({ page }) => {
    const readOnly = fileURLToPath(new URL('./fixtures/readonly_protected.docx', import.meta.url));
    await boot(page);
    await openFile(page, picked(readFileSync(readOnly)));
    await expect(badge(page)).toHaveText('Read-only');
    const top = (await page.locator('canvas').first().boundingBox())!;
    await page.mouse.dblclick(top.x + top.width / 2, top.y + 30);
    await expect(toast(page)).toContainText('this page has no header or footer here');
    expect(readZipEntry(await saveFile(page), '[Content_Types].xml')).not.toContain('header');
});
