/* Issue #1035 — a cross-reference leads to what it names, like a link: made with
 * the dialog, followed with the real mouse and keys. */
import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { block, caretRectAt, client, openDocx, p } from './helpers/tables';

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>' +
        '<w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>',
);
const HEADING = '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr>';

const card = (page: Page) => page.getByRole('dialog', { name: 'Cross-reference', exact: true });
const tip = (page: Page) => page.getByRole('tooltip');
const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

/** Client px of a point just inside the character at `offset` of the first
 *  paragraph; the caret goes there. */
async function at(page: Page, offset: number): Promise<{ x: number; y: number }> {
    const r = await caretRectAt(page, block(0), offset);
    await settle(page);
    return client(page, r.x + 2, r.y + r.h / 2);
}

test('Ctrl+click and Alt+Enter on a cross-reference go to what it names', async ({ page }) => {
    await boot(page);
    const body = p('See ') + p('between') + p('The goal', HEADING);
    await openDocx(page, 'references.docx', storedDocx(documentXml(body), STYLES));
    await expect.poll(() => documentText(page)).toBe('See \nbetween\nThe goal');

    await caretRectAt(page, block(0), 4);
    await (await ribbonTool(page, 'References', 'Cross-reference')).click();
    const dialog = card(page);
    await dialog.getByRole('combobox', { name: 'Reference type' }).selectOption('Heading');
    await dialog.getByRole('listbox', { name: 'For which' }).selectOption({ label: 'The goal' });
    await dialog.getByRole('button', { name: 'Insert' }).click();
    await expect(dialog).toBeHidden();
    await input(page).focus();
    await page.keyboard.type(' now');
    expect(await documentText(page)).toBe('See The goal now\nbetween\nThe goal');

    /* The pointer that rests on it learns what it is. */
    const beside = await at(page, 1);
    const on = await at(page, 4);
    await page.mouse.move(beside.x, beside.y);
    await page.mouse.move(on.x, on.y);
    await expect(tip(page)).toContainText('Cross-reference');
    await expect(tip(page)).toContainText('The goal');
    await expect(tip(page)).toContainText('click to follow');

    /* A click shows the card, without the tools of a link one can edit. */
    await page.mouse.click(on.x, on.y);
    await expect(card(page)).toContainText('The goal');
    await expect(card(page).getByRole('button')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(card(page)).toHaveCount(0);

    /* The hand, and the way there. */
    const cursor = () =>
        page.locator('.editor-page canvas').first().evaluate((c) => (c as HTMLElement).style.cursor);
    await page.keyboard.down('Control');
    await page.mouse.move(on.x + 3, on.y);
    await expect.poll(cursor).toBe('pointer');
    await page.mouse.click(on.x + 3, on.y);
    await page.keyboard.up('Control');
    await settle(page);
    await page.keyboard.type('X');
    expect(await documentText(page)).toBe('See The goal now\nbetween\nXThe goal');

    await caretRectAt(page, block(0), 12);
    await input(page).focus();
    await page.keyboard.press('Alt+Enter');
    await settle(page);
    await page.keyboard.type('Y');
    expect(await documentText(page)).toBe('See The goal now\nbetween\nYXThe goal');

    /* The dialog of links makes a new one there; it does not take the
       reference for one. */
    await caretRectAt(page, block(0), 12);
    await input(page).focus();
    await page.keyboard.press('Control+k');
    const link = page.locator('.nge-dialog');
    await expect(link.getByRole('button', { name: 'Insert' })).toBeVisible();
    await page.keyboard.press('Escape');
});
