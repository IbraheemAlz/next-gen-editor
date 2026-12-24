/* Issue #1127 - an Open whose save took longer than the browser counts a click
 * waits for one more. What is typed until then is asked about, as in every
 * other way out of a document. */
import { expect, test, type Page } from '@playwright/test';
import { answerBoxes, asked, holdWrites, releaseWrites, useDisk } from './helpers/disk';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';

const REPORT = storedDocx(documentXml('<w:p><w:r><w:t>The report</w:t></w:r></w:p>'));

/** The browser forgets a click after a few seconds. */
const clickCounts = (page: Page, isActive: boolean): Promise<void> =>
    page.evaluate((isActive) => {
        Object.defineProperty(navigator, 'userActivation', {
            configurable: true,
            value: { isActive },
        });
    }, isActive);

test('"Choose a file…" asks about what was typed since the save', async ({ page }) => {
    await useDisk(page, { 'Report.docx': REPORT });
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Saved.');
    await settle(page);

    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Open/ }).click();
    const question = page.getByRole('dialog', { name: 'Save your changes?' });
    await holdWrites(page);
    await answerBoxes(page, 'Mine.docx', 'Report.docx');
    await question.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.locator('.nge-fm__save')).toHaveText('Saving “Mine.docx”…');
    await clickCounts(page, false);
    await releaseWrites(page);
    const note = page.getByRole('button', { name: 'Choose a file…' });
    await expect(note).toBeVisible();
    await clickCounts(page, true);

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type(' Not saved.');
    await settle(page);
    await note.click();
    await expect(question).toBeVisible();
    expect(await asked(page), 'no box for a file yet').toEqual(['save document.docx']);
    await question.getByRole('button', { name: 'Cancel' }).click();
    expect(await documentText(page)).toBe('Saved. Not saved.');
});
