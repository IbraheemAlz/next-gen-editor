import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, protectionSettingsXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { expectNoMessage, toast } from './helpers/messages';
import { reviewRows } from './helpers/review';
import { openDocx, p, pickTableSize } from './helpers/tables';

/* Issue #814 - a document that is protected for tracked changes takes every
 * change the editor records: an alignment, a list, a table and its rows, a
 * page turned on its side. Each is a card of the review pane and a record in
 * the file. What no record can say stays closed, with the reason. Real clicks
 * and keys; the evidence is the file File -> Save writes. */

const INPUT = 'textarea[data-nge-hidden-input]';
const REASON = 'Not available: this document is protected (tracked changes only)';
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>';

const saved = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

test('a document for tracked changes takes what is recorded', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    const body = documentXml(p('Dear reader') + p('one') + p('two') + SECTION);
    const settings = protectionSettingsXml('trackedChanges');
    await openDocx(page, 'protected.docx', storedDocx(body, undefined, settings));
    await expect(page.locator('.nge-protection')).toContainText('Tracked changes only');

    /* A paragraph and a list. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await (await ribbonTool(page, 'Home', 'Align center')).click();
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(1);
    await page.keyboard.press('Control+End');
    await (await ribbonTool(page, 'Home', 'Bulleted list')).click();
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(2);

    /* A table, and one more row of it. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await pickTableSize(page, 2, 2);
    await page.keyboard.type('x');
    await openTab(page, 'Table');
    await expect(button(page, 'Insert row below')).toBeEnabled();
    await button(page, 'Insert row below').click();
    await settle(page);
    for (const name of ['Insert column left', 'Merge cells']) {
        await expect(button(page, name)).toBeDisabled();
        await expect(button(page, name)).toHaveAttribute('title', REASON);
    }

    /* The page on its side; mirrored margins are a setting nothing records. */
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const dialog = page.getByRole('dialog', { name: 'Page Setup' });
    await expect(dialog.getByLabel('Multiple pages')).toBeDisabled();
    await dialog.getByRole('radio', { name: 'Landscape' }).click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    await expectNoMessage(toast(page));

    const xml = await saved(page);
    expect(xml.match(/<w:pPrChange /g)).toHaveLength(2);
    expect(xml.match(/<w:trPr>(?:(?!<\/w:trPr>).)*<w:ins /g)).toHaveLength(3);
    expect(xml.match(/<w:sectPrChange /g)).toHaveLength(1);
});

test('its menu of breaks is open, and every break is recorded', async ({ page }) => {
    await boot(page);
    const body = documentXml(p('Dear reader') + p('two') + SECTION);
    const settings = protectionSettingsXml('trackedChanges');
    await openDocx(page, 'protected.docx', storedDocx(body, undefined, settings));
    await expect(page.locator('.nge-protection')).toContainText('Tracked changes only');

    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    for (const name of [/^Text Wrapping Break/, /^Column Break/, /^Page Break/]) {
        await openTab(page, 'Layout');
        await button(page, 'Insert break').click();
        await page.getByRole('menuitem', { name }).click();
        await settle(page);
    }
    await expectNoMessage(toast(page));

    const inserted = (await saved(page)).match(/<w:ins [^>]*>.*?<\/w:ins>/gs)?.join('') ?? '';
    expect(inserted).toContain('<w:br w:type="textWrapping" w:clear="all"/>');
    expect(inserted).toContain('<w:br w:type="column"/>');
    expect(inserted).toContain('<w:br w:type="page"/>');
});
