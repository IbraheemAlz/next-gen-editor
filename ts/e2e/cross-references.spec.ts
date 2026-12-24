import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #866 — References > Cross-reference: a field that repeats a heading,
 * a figure, a note or a bookmark, brought up to date by F9. `__dispatch` only
 * sets the document up and reads back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const pos = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

async function openText(page: Page, text: string): Promise<void> {
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode(text),
        format: 'plain_text',
        name: 'references.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

async function caret(page: Page, block: number, offset: number): Promise<void> {
    const at = pos(block, offset);
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await settle(page);
    await page.locator('textarea').first().focus();
}

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Cross-reference', exact: true });
const lines = async (page: Page) => (await documentText(page)).split('\n');

/** Insert a reference at the caret through the menu and the dialog. */
async function refer(page: Page, type: string, to: string, which: string): Promise<void> {
    await page.getByRole('button', { name: 'References', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Cross-reference…' }).click();
    const d = dialog(page);
    await d.getByRole('combobox', { name: 'Reference type' }).selectOption({ label: type });
    await d.getByRole('combobox', { name: 'Insert reference to' }).selectOption({ label: to });
    await d.getByRole('listbox', { name: 'For which' }).selectOption({ label: which });
    await d.getByRole('button', { name: 'Insert' }).click();
    await expect(d).toBeHidden();
    await settle(page);
}

test('a reference repeats a heading and follows it with F9; one undo takes it out', async ({
    page,
}) => {
    await boot(page);
    await openText(page, 'see \nFirst heading\nbody');
    await dispatch(page, {
        type: 'APPLY_STYLE',
        range: { start: pos(1, 0), end: pos(1, 0) },
        style_id: 'Heading1',
    });
    await caret(page, 0, 4);
    await refer(page, 'Heading', 'Heading text', 'First heading');
    /* The caret is behind it, and what is typed there is not part of it. */
    await page.keyboard.type('!');
    await settle(page);
    expect(await lines(page)).toEqual(['see First heading!', 'First heading', 'body']);
    await caret(page, 1, 0);
    await page.keyboard.type('The ');
    await page.keyboard.press('F9');
    await settle(page);
    expect((await lines(page))[0]).toBe('see The First heading!');

    await caret(page, 2, 4);
    await refer(page, 'Heading', 'Page number', 'The First heading');
    expect((await lines(page))[2]).toBe('body1');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect((await lines(page))[2]).toBe('body');
});

test('figures and notes are referred to by their numbers, bookmarks by their text', async ({
    page,
}) => {
    await boot(page);
    await openText(page, 'see \npicture\nword');
    const caption = (block: number, text: string) =>
        caret(page, block, 0).then(() =>
            dispatch(page, {
                type: 'INSERT_CAPTION',
                label: 'Figure',
                text,
                number: 'Arabic',
                above: false,
                without_label: false,
            }),
        );
    await caption(1, 'A chart');
    await caret(page, 0, 4);
    await refer(page, 'Figure', 'Only label and number', 'Figure 1 A chart');
    expect((await lines(page))[0]).toBe('see Figure 1');
    await caption(0, 'In front');
    await page.keyboard.press('F9');
    await settle(page);
    expect((await lines(page))[0]).toBe('see Figure 2');

    const word = (await lines(page)).indexOf('word');
    await dispatch(page, { type: 'INSERT_FOOTNOTE', at: pos(word, 4) });
    await page.keyboard.type('The note');
    await dispatch(page, { type: 'EXIT_HEADER_FOOTER' });
    await caret(page, word, 0);
    await refer(page, 'Footnote', 'Footnote number', '1 The note');
    expect((await lines(page))[word]).toMatch(/^1word/);

    const range = { start: pos(word, 1), end: pos(word, 5) };
    await dispatch(page, { type: 'SET_SELECTION', range, caret: range.end });
    await dispatch(page, { type: 'ADD_BOOKMARK', name: 'Here' });
    await caret(page, 0, 0);
    await refer(page, 'Bookmark', 'Bookmark text', 'Here');
    expect((await lines(page))[0]).toBe('wordsee Figure 2');
});

test('a type the document has none of says so', async ({ page }) => {
    await boot(page);
    await openText(page, 'text');
    await caret(page, 0, 4);
    await page.getByRole('button', { name: 'References', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Cross-reference…' }).click();
    await expect(dialog(page).getByText('The document has none yet.')).toBeVisible();
    await expect(dialog(page).getByRole('button', { name: 'Insert' })).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    expect(await documentText(page)).toBe('text');
});

test('a reference put behind a hidden word shows', async ({ page }) => {
    await boot(page);
    await openText(page, 'see secret\nFirst heading');
    await dispatch(page, {
        type: 'APPLY_STYLE',
        range: { start: pos(1, 0), end: pos(1, 0) },
        style_id: 'Heading1',
    });
    await dispatch(page, {
        type: 'APPLY_FORMATTING',
        range: { start: pos(0, 4), end: pos(0, 10) },
        attrs: { effects: { hidden: true } },
    });
    await caret(page, 0, 10);
    await expect(page.locator('.a11y-mirror p').first()).toHaveText('see ');
    await refer(page, 'Heading', 'Heading text', 'First heading');
    await expect(page.locator('.a11y-mirror p').first()).toHaveText('see First heading');
});
