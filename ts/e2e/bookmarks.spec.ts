import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, settle } from './helpers/editor';
import { RED, clickRect, images, insertPng, waitForImages } from './helpers/images';
import { expectNoMessage, toast } from './helpers/messages';

/* Issue #866 — bookmarks through the References menu: the dialog marks the
 * selection, lists by name and by place, goes to one wherever it is and
 * deletes one; typing around a bookmark keeps it the way Word does.
 * `__dispatch` only sets the document up and reads back. */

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
        name: 'bookmarks.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

async function select(page: Page, from: [number, number], to: [number, number]): Promise<void> {
    await dispatch(page, {
        type: 'SET_SELECTION',
        range: { start: top(...from), end: top(...to) },
        caret: top(...to),
    });
    await settle(page);
    await page.locator('textarea').first().focus();
}

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Bookmark' });
/** The list, once the engine has answered with it. */
const expectNames = (page: Page, names: string[]) =>
    expect(dialog(page).locator('option')).toHaveText(names);

async function openDialog(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'References', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Bookmark…' }).click();
    await expect(dialog(page)).toBeVisible();
}

/** Name the selection through the dialog, with the keyboard. */
async function addBookmark(page: Page, name: string): Promise<void> {
    await openDialog(page);
    await page.keyboard.type(name);
    await page.keyboard.press('Enter');
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

const selectedText = async (page: Page): Promise<string> =>
    (await dispatch(page, { type: 'GET_SELECTION_AS_CLIPBOARD' })).plain;

async function goTo(page: Page, name: string): Promise<void> {
    await openDialog(page);
    await dialog(page).getByRole('listbox').selectOption(name);
    await dialog(page).getByRole('button', { name: 'Go to' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

test('a bookmark is added, listed by name and by place, gone to and deleted', async ({ page }) => {
    await boot(page);
    await openText(page, 'first line\nsecond line\nالسطر الثالث');
    await select(page, [1, 0], [1, 6]);
    await addBookmark(page, 'Zebra');
    await select(page, [2, 0], [2, 10]);
    await addBookmark(page, 'السطر_1');
    await select(page, [2, 5], [2, 5]);
    await addBookmark(page, 'Apple');

    await openDialog(page);
    await expectNames(page, ['Apple', 'Zebra', 'السطر_1']);
    await dialog(page).getByRole('radio', { name: 'Location' }).check();
    await expectNames(page, ['Zebra', 'السطر_1', 'Apple']);
    await dialog(page).getByRole('listbox').selectOption('Zebra');
    await expect(dialog(page).getByRole('textbox')).toHaveValue('Zebra');
    await dialog(page).getByRole('button', { name: 'Go to' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
    expect(await selectedText(page)).toBe('second');

    /* The focus is back in the text: typing replaces what is selected, and
       with it the bookmark. The order chosen last is kept. */
    await page.keyboard.type('2nd');
    await openDialog(page);
    await expectNames(page, ['السطر_1', 'Apple']);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    expect(await documentText(page)).toBe('first line\n2nd line\nالسطر الثالث');
});

test('deleting a bookmark keeps its text and can be undone', async ({ page }) => {
    await boot(page);
    await openText(page, 'one two');
    await select(page, [0, 0], [0, 3]);
    await addBookmark(page, 'First');
    await select(page, [0, 4], [0, 7]);
    await addBookmark(page, 'Second');
    await openDialog(page);
    await dialog(page).getByRole('textbox').fill('first');
    await dialog(page).getByRole('button', { name: 'Delete' }).click();
    await expectNames(page, ['Second']);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await page.keyboard.press('Control+z');
    await settle(page);
    await openDialog(page);
    await expectNames(page, ['First', 'Second']);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    expect(await documentText(page)).toBe('one two');
});

test('a name Word does not take is refused in the dialog, with the reason', async ({ page }) => {
    await boot(page);
    await openText(page, 'text');
    await openDialog(page);
    const why = dialog(page).getByRole('alert');
    const add = dialog(page).getByRole('button', { name: 'Add' });
    await dialog(page).getByRole('textbox').fill('two words');
    await add.click();
    await expect(why).toContainText('no spaces');
    await dialog(page).getByRole('textbox').fill('2nd');
    await expect(why).toHaveText('');
    await add.click();
    await expect(why).toContainText('starts with a letter');
    await expect(dialog(page)).toBeVisible();
    await expectNoMessage(toast(page));
    await expect(dialog(page).getByRole('button', { name: 'Go to' })).toBeDisabled();
    await dialog(page).getByRole('textbox').fill('second');
    await add.click();
    await expect(dialog(page)).toBeHidden();
});

test('typing at the ends of a bookmark keeps it the way Word does', async ({ page }) => {
    await boot(page);
    await openText(page, 'one two three');
    await select(page, [0, 4], [0, 7]);
    await addBookmark(page, 'Two');
    /* Selected, collapsed to its end by the arrow key and typed behind. */
    await page.locator('textarea').first().focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.type('!');
    await goTo(page, 'Two');
    expect(await selectedText(page)).toBe('two');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('x');
    await goTo(page, 'Two');
    expect(await selectedText(page)).toBe('xtwo');
    expect(await documentText(page)).toBe('one xtwo! three');
});

test('go to reaches a header and comes back to the body', async ({ page }) => {
    await boot(page);
    await openText(page, 'body text');
    await select(page, [0, 0], [0, 4]);
    await addBookmark(page, 'Body');
    await dispatch(page, { type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' });
    await settle(page);
    await page.locator('textarea').first().focus();
    await page.keyboard.type('title');
    await page.keyboard.press('Shift+Home');
    await settle(page);
    await addBookmark(page, 'Head');

    await goTo(page, 'Body');
    expect(await selectedText(page)).toBe('body');
    await openDialog(page);
    await expect(dialog(page).locator('option', { hasText: 'Head (header)' })).toHaveCount(1);
    await page.keyboard.press('Escape');
    await goTo(page, 'Head');
    expect(await selectedText(page)).toBe('title');
    await page.keyboard.type('Report');
    await settle(page);
    expect(await documentText(page)).toBe('Report');
    await goTo(page, 'Body');
    expect(await documentText(page)).toBe('body text');
});

test('a selected picture is what the bookmark covers', async ({ page }) => {
    await boot(page);
    await openText(page, 'before');
    await select(page, [0, 6], [0, 6]);
    await insertPng(page, RED);
    const [picture] = await waitForImages(page, 1);
    await select(page, [0, 0], [0, 0]);
    await clickRect(page, picture!.rect);
    await addBookmark(page, 'Picture');
    await select(page, [0, 0], [0, 0]);
    await goTo(page, 'Picture');
    await page.keyboard.press('Delete');
    await settle(page);
    expect(await images(page)).toHaveLength(0);
    expect(await documentText(page)).toBe('before');
    await openDialog(page);
    await expectNames(page, []);
});

/** A click and the menu in one task: the engine's own caret is what is
 *  marked, not the shell's mirror of it. */
test('the bookmark is where the engine caret is, not where the shell last saw it', async ({ page }) => {
    await boot(page);
    await openText(page, 'one two');
    await select(page, [0, 0], [0, 0]);
    await burst(page, ['X']);
    await addBookmark(page, 'After');
    await goTo(page, 'After');
    await page.keyboard.type('Y');
    expect(await documentText(page)).toBe('XYone two');
});
