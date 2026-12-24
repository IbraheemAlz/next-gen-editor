import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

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
    await page.getByRole('button', { name: 'References', exact: true }).click();
    await page.getByRole('menuitem', { name: item }).click();
    await expect(dialog(page, name)).toBeVisible();
}

async function caption(page: Page, block: number, text: string): Promise<void> {
    await caret(page, block, 0);
    await openDialog(page, 'Caption…', 'Caption');
    await expect(dialog(page, 'Caption').locator('output')).toHaveText(/\d/);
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
    await openDialog(page, 'Table of figures…', 'Table of figures');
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

test('without captions the dialog says so, and a table cell takes none', async ({ page }) => {
    await boot(page);
    await openText(page, 'text');
    await caret(page, 0, 4);
    await openDialog(page, 'Table of figures…', 'Table of figures');
    const figures = dialog(page, 'Table of figures');
    await expect(figures.getByText('No captions yet')).toBeVisible();
    await expect(figures.getByRole('button', { name: 'Insert' })).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(figures).toBeHidden();

    await dispatch(page, { type: 'INSERT_TABLE_AT_CARET', rows: 1, cols: 1 });
    await settle(page);
    await page.getByRole('button', { name: 'References', exact: true }).click();
    const item = page.getByRole('menuitem', { name: 'Table of figures…' });
    await expect(item).toBeDisabled();
    await expect(item).toHaveAttribute('title', /outside other tables/);
});
