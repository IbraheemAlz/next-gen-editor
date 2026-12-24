import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { mirrorRows } from './helpers/cells';

/* Issue #866 — References > Table of figures: the captions of a label with
 * their pages, brought up to date by F9. `__dispatch` only sets the document
 * up and reads back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

async function openText(page: Page, text: string): Promise<void> {
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'figures.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

async function caret(page: Page, block: number, offset: number): Promise<void> {
    const at = { path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset };
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await settle(page);
    await page.locator('textarea').first().focus();
}

const dialog = (page: Page, name: string) => page.getByRole('dialog', { name, exact: true });

async function openDialog(page: Page, item: string, name: string): Promise<void> {
    await (await ribbonTool(page, 'References', item)).click();
    await expect(dialog(page, name)).toBeVisible();
}

async function caption(page: Page, block: number, text: string): Promise<void> {
    await caret(page, block, 0);
    await openDialog(page, 'Caption', 'Caption');
    await page.keyboard.type(text);
    await page.keyboard.press('Enter');
    await expect(dialog(page, 'Caption')).toBeHidden();
    await settle(page);
}

test('a table of figures lists the captions with their pages, and F9 updates it', async ({
    page,
}) => {
    await boot(page);
    await openText(page, 'contents\nfirst\nsecond');
    await caret(page, 2, 0);
    await page.keyboard.press('Control+Enter');
    await settle(page);
    await caption(page, 1, 'One');
    const last = (await documentText(page)).split('\n').length - 1;
    await caption(page, last, 'Two');

    await caret(page, 0, 8);
    await openDialog(page, 'Table of Figures', 'Table of figures');
    const figures = dialog(page, 'Table of figures');
    await expect(figures.getByRole('combobox', { name: 'Captions' })).toHaveValue('Figure');
    await figures.getByRole('button', { name: 'Insert' }).click();
    await expect(figures).toBeHidden();
    await settle(page);
    const lines = (await documentText(page)).split('\n');
    expect(lines.slice(0, 3)).toEqual(['contents', 'Figure 1 One\t1', 'Figure 2 Two\t2']);

    /* A new caption in front of them: F9 lists it and the new numbers. */
    await caption(page, 0, 'Zero');
    await page.locator('textarea').first().focus();
    await page.keyboard.press('F9');
    await settle(page);
    expect((await documentText(page)).split('\n').slice(1, 5)).toEqual([
        'Figure 1 Zero',
        'Figure 1 Zero\t1',
        'Figure 2 One\t1',
        'Figure 3 Two\t2',
    ]);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    expect((await documentText(page)).split('\n').slice(0, 3)).toEqual(lines.slice(0, 3));
});

test('without captions the dialog says so', async ({ page }) => {
    await boot(page);
    await openText(page, 'text');
    await caret(page, 0, 4);
    await openDialog(page, 'Table of Figures', 'Table of figures');
    const figures = dialog(page, 'Table of figures');
    await expect(figures.getByText('No captions yet')).toBeVisible();
    await expect(figures.getByRole('button', { name: 'Insert' })).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(figures).toBeHidden();
});

/* Issue #1147 — where the caret is, as in Word. */
test('a table cell takes one, and F9 keeps it up to date', async ({ page }) => {
    await boot(page);
    await openText(page, 'first\nsecond');
    await caption(page, 1, 'One');
    await caret(page, 0, 5);
    await dispatch(page, { type: 'INSERT_TABLE_AT_CARET', rows: 1, cols: 2 });
    await settle(page);
    await openDialog(page, 'Table of Figures', 'Table of figures');
    const figures = dialog(page, 'Table of figures');
    await figures.getByRole('button', { name: 'Insert' }).click();
    await expect(figures).toBeHidden();
    await settle(page);
    /* Behind the empty paragraph the caret was in, as in the body. */
    expect((await mirrorRows(page))[0]).toEqual(['|Figure 1 One\t1', '']);

    await caption(page, 0, 'Zero');
    await page.locator('textarea').first().focus();
    await page.keyboard.press('F9');
    await settle(page);
    const both = '|Figure 1 Zero\t1|Figure 2 One\t1';
    expect((await mirrorRows(page))[0]).toEqual([both, '']);
});
