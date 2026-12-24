import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import { readZipEntry } from './helpers/docx';
import { boot, ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';

/* Issue #1174 - the line under a header. Home > Paragraph borders was grey in a
 * header, a footer, a note and a text box, though the engine draws it there. */

/* Many steps each: a busy machine needs more than the usual 30 s. */
test.describe.configure({ timeout: 90_000 });

const press = (tab: 'Insert' | 'References', name: string) => async (page: Page) =>
    (await ribbonTool(page, tab, name)).click();

const PLACES: [string, string, 'Bottom' | 'Top', (page: Page) => Promise<void>][] = [
    [
        'header',
        'word/header1.xml',
        'Bottom',
        async (page) => {
            const card = await pageCard(page, 0);
            await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
        },
    ],
    ['footnote', 'word/footnotes.xml', 'Top', press('References', 'Insert footnote')],
    ['text box', 'word/document.xml', 'Bottom', press('Insert', 'Insert text box')],
];

for (const [place, part, edge, enter] of PLACES) {
    test(`a line at a paragraph of a ${place}`, async ({ page }) => {
        await boot(page);
        await enter(page);
        await settle(page);
        await page.keyboard.type('Kopf');
        const button = await ribbonTool(page, 'Home', 'Paragraph borders');
        await expect(button).toHaveAttribute('aria-pressed', 'false');
        await button.click();
        const dialog = page.getByRole('dialog', { name: 'Paragraph Borders' });
        await dialog.getByRole('button', { name: `${edge} border` }).click();
        await dialog.getByRole('button', { name: 'Apply' }).click();
        await expect(dialog).toHaveCount(0);
        await expect(button).toHaveAttribute('aria-pressed', 'true');

        /* The keys are where they were: in the same paragraph. */
        await page.keyboard.type('zeile');
        await settle(page);
        const line = new RegExp(`<w:pBdr><w:${edge.toLowerCase()} [^>]*/></w:pBdr>(?:(?!</w:p>).)*Kopfzeile`);
        const saved = async () => readZipEntry(new Uint8Array(await saveFile(page)), part);
        expect(await saved()).toMatch(line);

        /* One step for the word, one for the line. */
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('ControlOrMeta+z');
        await page.keyboard.press('ControlOrMeta+z');
        await expect(button).toHaveAttribute('aria-pressed', 'false');
        const without = await saved();
        expect(without).not.toContain('<w:pBdr>');
        expect(without).toContain('Kopf');
    });
}
