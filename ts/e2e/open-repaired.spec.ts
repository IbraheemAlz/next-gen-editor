import { expect, test, type Page } from '@playwright/test';
import { answerBoxes, asked, onDisk, textOnDisk, useDisk, written } from './helpers/disk';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText } from './helpers/editor';
import { pickFile } from './helpers/files';

/* Issue #496 - a damaged file is not only refused: "Open what can be read"
 * opens the text up to the damage as a new document, says what is missing, and
 * never writes into the damaged file. Every damaged file here is a sound one
 * that was cut off. */

const WORD = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const lines = Array.from({ length: 30 }, (_, i) => `Line ${i + 1} of the report`);
const paragraph = (text: string) => `<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`;
const WHOLE = storedDocx(documentXml(lines.map(paragraph).join('')));

/** The file as a download leaves it that broke off behind `text`. */
function brokenOffBehind(text: string): Buffer {
    const at = Buffer.from(WHOLE).indexOf(text);
    expect(at).toBeGreaterThan(0);
    return Buffer.from(WHOLE.slice(0, at + text.length));
}

const CUT = brokenOffBehind('Line 12 of the');

const pick = (page: Page, name: string, buffer: Buffer) =>
    pickFile(page, { name, mimeType: WORD, buffer });
const offer = (page: Page) => page.getByRole('button', { name: 'Open what can be read' });
const refusal = (page: Page) => page.locator('.nge-fm__error');
/** "Saved" or "Not saved", beside the name of the document. */
const state = (page: Page) => page.locator('.nge-docname__state');

test('a file that broke off opens up to the break and saves as a new document', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await pick(page, 'Report.docx', CUT);

    /* Refused as ever, now with an offer; nothing happens by itself. */
    await expect(refusal(page)).toContainText('This document is damaged and cannot be opened');
    await expect(offer(page)).toBeVisible();
    expect(await documentText(page)).not.toContain('Line 1');

    await offer(page).click();
    await expect.poll(() => documentText(page)).toContain('Line 11 of the report');
    const text = (await documentText(page)).trim().split('\n');
    expect(text).toEqual([...lines.slice(0, 11), 'Line 12 of the']);
    await expect(refusal(page)).toHaveCount(0);

    /* What is missing is said, once. */
    const report = page.locator('.nge-open-warnings');
    await expect(report).toContainText('This file is damaged.');
    await expect(report).toContainText('the file itself was not changed');
    await expect(state(page), 'it is in no file yet').toHaveText('Not saved');

    /* An edit and a save: a sound file under a name of its own. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('New ');
    const download = page.waitForEvent('download');
    await page.keyboard.press('Control+s');
    const saved = await download;
    expect(saved.suggestedFilename()).toBe('Report (repaired).docx');
    const chunks: Buffer[] = [];
    for await (const chunk of await saved.createReadStream()) chunks.push(chunk as Buffer);
    await expect(state(page)).toHaveText('Saved');
    await pick(page, 'again.docx', Buffer.concat(chunks));
    await expect(report).toHaveCount(0);
    await expect.poll(() => documentText(page)).toContain('New Line 1 of the report');
    await expect(refusal(page)).toHaveCount(0);
});

test('Save never goes into the damaged file', async ({ page }) => {
    test.setTimeout(90_000);
    await useDisk(page, { 'Report.docx': CUT });
    await boot(page);
    await answerBoxes(page, 'Report.docx', 'Rescued.docx');
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Open/ }).click();
    await offer(page).click();
    await expect.poll(() => documentText(page)).toContain('Line 11 of the report');

    /* It is in no file yet: another document asks before it takes its place. */
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^New/ }).click();
    const question = page.getByRole('dialog', { name: 'Save your changes?' });
    await question.getByRole('button', { name: 'Cancel' }).click();
    expect(await documentText(page)).toContain('Line 11 of the report');

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+s');
    await expect.poll(() => written(page)).toEqual(['Rescued.docx']);
    expect(await asked(page)).toEqual(['open', 'save Report (repaired).docx']);
    expect((await onDisk(page, 'Report.docx')).equals(CUT)).toBe(true);
    expect(await textOnDisk(page, 'Rescued.docx')).toContain('Line 12 of the');
});

test('a file with nothing left in it gets no offer', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await pick(page, 'Empty.docx', Buffer.from('not a package at all'));
    await expect(refusal(page)).toContainText('This document is damaged');
    await expect(offer(page)).toHaveCount(0);

    /* One part is there, but none of the text: the offer, then a refusal. */
    await pick(page, 'Report.docx', brokenOffBehind('</Types>'));
    await offer(page).click();
    await expect(refusal(page)).toContainText("nothing of the document's text can be read");
    await expect(offer(page)).toHaveCount(0);
});
