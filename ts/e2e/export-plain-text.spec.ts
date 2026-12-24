import { expect, test } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { exportAs, newDocument, openFile } from './helpers/files';

/* Issue #1091 — File > Export > Plain Text wrote "[footnote]" and none of the
 * notes. */
test('a .txt file has the notes behind the text, with their numbers', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('Alpha');
    for (const [tool, close, text] of [
        ['Insert footnote', 'Close footnote editing', 'At the foot'],
        ['Insert endnote', 'Close endnote editing', 'At the end'],
        ['Insert footnote', 'Close footnote editing', 'كما ورد'],
    ] as const) {
        await (await ribbonTool(page, 'References', tool)).click();
        await expect(page.getByRole('button', { name: close })).toBeVisible();
        await page.keyboard.type(text);
        await page.getByRole('button', { name: close }).click();
        await page.keyboard.type(' beta');
        await settle(page);
    }
    const file = await exportAs(page, 'Plain Text');
    const text =
        'Alpha[1] beta[i] beta[2] beta\n\n' +
        '[1] At the foot\n[2] كما ورد\n\n' +
        '[i] At the end';
    expect(file.toString('utf8')).toBe(text);

    /* And it opens as readable text. */
    await openFile(page, { name: 'notes.txt', mimeType: 'text/plain', buffer: file });
    await expect(page.locator('.a11y-mirror')).toContainText('[2] كما ورد');
});
