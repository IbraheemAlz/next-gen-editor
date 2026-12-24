import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import {
    answerBoxes,
    asked,
    holdWrites,
    releaseWrites,
    textOnDisk,
    useDisk,
} from './helpers/disk';
import { documentXml, storedDocx } from './helpers/docx';

/* Issue #1127 — Open asked first, the save it was answered with took longer
 * than the browser remembers a click, and "Choose a file…" waits at the bottom
 * of the window for one more. The writer goes on writing beside it: that text
 * is in no file, so the button asks again. */

const REPORT = {
    'Report.docx': storedDocx(documentXml('<w:p><w:r><w:t>The report</w:t></w:r></w:p>')),
};

const question = (page: Page) => page.getByRole('dialog', { name: 'Save your changes?' });
const note = (page: Page) => page.locator('.nge-fm__save');
const choose = (page: Page) => page.getByRole('button', { name: 'Choose a file…' }).click();

/** The browser forgets a click after a few seconds. */
const forgetClick = (page: Page, forgotten: boolean): Promise<void> =>
    page.evaluate((forgotten) => {
        Object.defineProperty(navigator, 'userActivation', {
            configurable: true,
            value: { isActive: !forgotten },
        });
    }, forgotten);

/** Open, "Save" (into Mine.docx) and a save that takes too long for the box
 *  behind it. */
async function openAfterSlowSave(page: Page): Promise<void> {
    await useDisk(page, REPORT);
    await boot(page);
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Saved.');
    await holdWrites(page);
    await answerBoxes(page, 'Mine.docx', 'Report.docx');
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Open/ }).click();
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(note(page)).toHaveText('Saving “Mine.docx”…');
    await forgetClick(page, true);
    await releaseWrites(page);
    await expect(note(page)).toContainText('The browser needs one more click');
    await forgetClick(page, false);
}

test('what was typed beside the note is saved before the next document takes its place', async ({
    page,
}) => {
    await openAfterSlowSave(page);
    await page.keyboard.type(' Typed since.');
    await settle(page);
    await choose(page);
    await expect(question(page)).toBeVisible();
    expect(await asked(page), 'no file has been asked for yet').toEqual(['save document.docx']);
    await question(page).getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => documentText(page)).toBe('The report');
    expect(await textOnDisk(page, 'Mine.docx')).toBe('Saved. Typed since.');
    await expect(note(page)).not.toContainText('one more click');
});

test('Cancel keeps the document, and the note has gone', async ({ page }) => {
    await openAfterSlowSave(page);
    await page.keyboard.type(' Typed since.');
    await choose(page);
    await question(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(question(page)).toHaveCount(0);
    await expect(note(page)).not.toContainText('one more click');
    expect(await documentText(page)).toBe('Saved. Typed since.');
});
