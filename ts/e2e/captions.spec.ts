import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { RED, clickRect, insertPng, waitForImages } from './helpers/images';

/* Issue #866 — captions through References > Caption: the label, its number
 * and the text of the selected picture, the caret's table or paragraph, one
 * undo step with the numbers behind it. `__dispatch` only sets the document
 * up and reads back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const top = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

async function openText(page: Page, text: string): Promise<void> {
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'captions.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

/** Put the caret there; answers the engine's selection event. */
async function caret(page: Page, block: number, offset: number): Promise<any> {
    const at = top(block, offset);
    const cmd = { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at };
    const evt = await dispatch(page, cmd);
    await settle(page);
    await page.locator('textarea').first().focus();
    return evt;
}

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Caption' });
const label = (page: Page) => dialog(page).getByRole('combobox', { name: 'Label', exact: true });
/** The label and number the dialog says the caption will have. */
const preview = (page: Page) => dialog(page).locator('output');

async function openDialog(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'References', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Caption…' }).click();
    await expect(dialog(page)).toBeVisible();
}

/** Type the caption's text and insert it, with the keyboard. */
async function finish(page: Page, text: string): Promise<void> {
    await page.keyboard.type(text);
    await page.keyboard.press('Enter');
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

test('captions count on, and one undo takes the caption and the new numbers', async ({ page }) => {
    await boot(page);
    await openText(page, 'first\nsecond');
    await caret(page, 1, 3);
    await openDialog(page);
    await expect(preview(page)).toHaveText('Figure 1');
    await finish(page, 'B');
    expect(await documentText(page)).toBe('first\nsecond\nFigure 1 B');

    await caret(page, 0, 0);
    await openDialog(page);
    await expect(preview(page)).toHaveText('Figure 1');
    await finish(page, 'A');
    expect(await documentText(page)).toBe('first\nFigure 1 A\nsecond\nFigure 2 B');

    await page.locator('textarea').first().focus();
    await page.keyboard.press('Control+z');
    expect(await documentText(page)).toBe('first\nsecond\nFigure 1 B');
    await page.keyboard.press('Control+y');
    expect(await documentText(page)).toBe('first\nFigure 1 A\nsecond\nFigure 2 B');
});

test('the caption has the style, the place and the number format chosen', async ({ page }) => {
    await boot(page);
    await openText(page, 'one\ntwo');
    await caret(page, 1, 0);
    await openDialog(page);
    await label(page).selectOption('New label…');
    await dialog(page).getByRole('textbox', { name: 'New label' }).fill('My Map');
    await dialog(page).getByLabel('Numbers').selectOption('I, II, III, …');
    await dialog(page).getByLabel('Above this paragraph').check();
    await expect(preview(page)).toHaveText('My Map I');
    await dialog(page).getByRole('textbox', { name: 'Caption' }).fill(': the city');
    await dialog(page).getByRole('button', { name: 'Insert' }).click();
    await expect(dialog(page)).toBeHidden();
    expect(await documentText(page)).toBe('one\nMy Map I: the city\ntwo');

    const sel = await caret(page, 1, 19);
    expect(sel.attrs_at_caret).toMatchObject({ font_size: 9, italic: true });

    /* The label is offered from now on. */
    await openDialog(page);
    await expect(label(page).locator('option')).toHaveText([
        'Figure',
        'Table',
        'Equation',
        'My Map',
        'New label…',
    ]);
    await page.keyboard.press('Escape');
});

test('a selected picture is captioned below, a table above, from inside it', async ({ page }) => {
    await boot(page);
    await openText(page, 'before\nafter');
    await caret(page, 0, 6);
    await insertPng(page, RED);
    const [picture] = await waitForImages(page, 1);
    await caret(page, 1, 0);
    await clickRect(page, picture!.rect);
    await openDialog(page);
    await expect(dialog(page).getByLabel('Below the picture')).toBeChecked();
    await finish(page, 'Red');
    /* The caret is behind the caption, the picture no longer selected. */
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('before\nFigure 1 Red!\nafter');

    await caret(page, 2, 5);
    await dispatch(page, { type: 'INSERT_TABLE_AT_CARET', rows: 1, cols: 1 });
    await settle(page);
    await page.locator('textarea').first().focus();
    await page.keyboard.type('cell');
    await openDialog(page);
    await expect(preview(page)).toHaveText('Table 1');
    await expect(dialog(page).getByLabel('Above the table')).toBeChecked();
    await finish(page, 'Totals');
    expect(await documentText(page)).toBe('before\nFigure 1 Red!\nafter\nTable 1 Totals\ncell\n');
});

test('Arabic text is offered the Arabic labels and gets a right-to-left caption', async ({
    page,
}) => {
    await boot(page);
    await openText(page, 'الفصل الأول');
    await caret(page, 0, 0);
    await openDialog(page);
    await expect(preview(page)).toHaveText('شكل 1');
    await finish(page, 'خريطة');
    expect(await documentText(page)).toBe('الفصل الأول\nشكل 1 خريطة');
    await expect(page.locator('.a11y-mirror p').nth(1)).toHaveAttribute('dir', 'rtl');
    await openDialog(page);
    await expect(preview(page)).toHaveText('شكل 2');
    await page.keyboard.press('Escape');
});

test('a header takes no caption, and the menu says so', async ({ page }) => {
    await boot(page);
    await openText(page, 'body');
    await dispatch(page, { type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' });
    await settle(page);
    await page.getByRole('button', { name: 'References', exact: true }).click();
    const item = page.getByRole('menuitem', { name: 'Caption…' });
    await expect(item).toBeDisabled();
    await expect(item).toHaveAttribute('title', /body of the document/);
    await expect(page.getByRole('menuitem', { name: 'Bookmark…' })).toBeEnabled();
});

test('submitted twice before the dialog knows its label, one caption goes in', async ({ page }) => {
    await boot(page);
    await openText(page, 'text');
    await caret(page, 0, 4);
    await page.getByRole('button', { name: 'References', exact: true }).click();
    /* In one task: no answer of the engine can come between. */
    await page.evaluate(() => {
        const items = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
        items.find((i) => i.textContent?.trim() === 'Caption…')?.click();
        const form = document.querySelector<HTMLFormElement>('.nge-dialog form');
        if (!form) throw new Error('the dialog did not open');
        form.requestSubmit();
        form.requestSubmit();
    });
    await expect(page.getByRole('dialog', { name: 'Caption', exact: true })).toBeHidden();
    await settle(page);
    expect(await documentText(page)).toBe('text\nFigure 1');
});

test('a choice made before the engine answers is kept', async ({ page }) => {
    await boot(page);
    await openText(page, 'text');
    await caret(page, 0, 4);
    await page.getByRole('button', { name: 'References', exact: true }).click();
    await page.evaluate(() => {
        const items = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')];
        items.find((i) => i.textContent?.trim() === 'Caption…')?.click();
        const select = document.querySelector<HTMLSelectElement>('.nge-dialog form select');
        if (!select) throw new Error('the dialog did not open');
        select.value = 'Table';
        select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await settle(page);
    await expect(preview(page)).toHaveText('Table 1');
    await page.keyboard.press('Escape');
});
