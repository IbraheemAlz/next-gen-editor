import { test, expect, type Locator, type Page } from '@playwright/test';
import { input, watchDocument } from './helpers/dialogs';
import { boot, settle, styleTool } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import { partXml } from './helpers/review';

/* Issue #1262 - a new document is set up before anything is written: Normal in
 * another size, the headings smaller. The style menu offered no "Edit style..."
 * for one of Word's own until something was in it. */

const editor = (page: Page): Locator => page.getByRole('dialog', { name: /Edit style/ });

/** The size of what is typed next, as the engine says it. */
async function size(page: Page): Promise<number> {
    await settle(page);
    return page.evaluate(() => (window as any).__told.attrs_at_caret.font_size);
}

async function setSize(page: Page, style: string, points: string): Promise<void> {
    await (await styleTool(page, style, 'Edit style…')).click();
    await editor(page)
        .locator('[data-nge-font-slot="Latin"][data-nge-field="size"]')
        .fill(points);
    await editor(page).getByRole('button', { name: 'Apply' }).click();
    await expect(editor(page)).toHaveCount(0);
    await settle(page);
}

test.beforeEach(async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await newDocument(page);
    await watchDocument(page);
});

test('Normal and a heading are set up before anything is written', async ({ page }) => {
    const before = await size(page);
    await setSize(page, 'Normal', '14');
    expect(await size(page)).toBe(14);
    await input(page).focus();
    await page.keyboard.press('Control+z');
    expect(await size(page)).toBe(before);
    await page.keyboard.press('Control+y');
    expect(await size(page)).toBe(14);

    await setSize(page, 'Heading 2', '30');
    await input(page).focus();
    await page.keyboard.type('Body');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+Alt+Digit2');
    await page.keyboard.type('Part');
    expect(await size(page)).toBe(30);

    const saved = await saveFile(page);
    const styles = partXml(saved, 'word/styles.xml');
    const says = (id: string): string =>
        new RegExp(`<w:style [^>]*w:styleId="${id}".*?</w:style>`, 's').exec(styles)?.[0] ?? '';
    expect(says('Normal')).toContain('<w:sz w:val="28"/>');
    expect(says('Heading2')).toContain('<w:sz w:val="60"/>');
    await openFile(page, {
        name: 'Set up.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: saved,
    });
    await input(page).focus();
    await page.keyboard.press('Control+Home');
    expect(await size(page)).toBe(14);
    await page.keyboard.press('Control+End');
    expect(await size(page)).toBe(30);
});

test('so is a style of characters; one that was only looked at stays out of the file', async ({
    page,
}) => {
    await (await styleTool(page, 'Title', 'Edit style…')).click();
    await expect(editor(page).getByLabel('Display name')).toHaveValue('Title');
    await editor(page).getByRole('button', { name: 'Apply' }).click();
    await expect(editor(page)).toHaveCount(0);

    await setSize(page, 'Emphasis', '20');
    const styles = partXml(await saveFile(page), 'word/styles.xml');
    expect(styles).toMatch(/w:styleId="Emphasis".*?<w:i\/>.*?<w:sz w:val="40"\/>.*?<\/w:style>/s);
    expect(styles).not.toContain('w:styleId="Title"');
});
