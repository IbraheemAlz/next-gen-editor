import { expect, test, type Page } from '@playwright/test';
import { copyKeys, count, editorPage, pasteKeys, savedXml } from './helpers/clipboard';
import { documentText, ribbonTool, settle } from './helpers/editor';

/* Issue #1035 - text that is cut and pasted elsewhere takes its bookmark along,
 * so what refers to it still finds it; a copy leaves it where it is. Real keys;
 * `__dispatch` only makes the headings and puts the selection. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const pos = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

async function select(page: Page, from: [number, number], to = from): Promise<void> {
    const [start, end] = [pos(...from), pos(...to)];
    await dispatch(page, { type: 'SET_SELECTION', range: { start, end }, caret: end });
    await settle(page);
    await page.locator('textarea').first().focus();
}

const lines = async (page: Page) => (await documentText(page)).split('\n');

async function press(page: Page, ...keys: string[]): Promise<void> {
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

/** "see <the first heading>, Alpha, Beta, end", the headings in Heading 1. */
async function referred(page: Page): Promise<void> {
    await page.keyboard.type('see ');
    for (const line of ['Alpha', 'Beta', 'end']) {
        await page.keyboard.press('Enter');
        await page.keyboard.type(line);
    }
    await settle(page);
    const range = { start: pos(1, 0), end: pos(2, 4) };
    await dispatch(page, { type: 'APPLY_STYLE', range, style_id: 'Heading1' });
    await select(page, [0, 4]);
    await (await ribbonTool(page, 'References', 'Cross-reference')).click();
    const d = page.getByRole('dialog', { name: 'Cross-reference', exact: true });
    await d.getByRole('combobox', { name: 'Reference type' }).selectOption({ label: 'Heading' });
    await d.getByRole('combobox', { name: 'Insert reference to' }).selectOption({ label: 'Heading text' });
    await d.getByRole('listbox', { name: 'For which' }).selectOption({ label: 'Alpha' });
    await d.getByRole('button', { name: 'Insert' }).click();
    await expect(d).toBeHidden();
    await settle(page);
    expect(await lines(page)).toEqual(['see Alpha', 'Alpha', 'Beta', 'end']);
}

test('a heading moved with cut and paste keeps what refers to it', async ({ context }) => {
    const page = await editorPage(context);
    await referred(page);
    /* The whole line with its end, put in front of the last one. */
    await select(page, [1, 0], [2, 0]);
    await copyKeys(page, 'Alpha', 'Control+x');
    expect(await lines(page)).toEqual(['see Alpha', 'Beta', 'end']);
    await select(page, [2, 0]);
    await pasteKeys(page);
    expect(await lines(page)).toEqual(['see Alpha', 'Beta', 'Alpha', 'end']);

    /* It is the same place: a change there reaches the reference. */
    await select(page, [2, 5]);
    await page.keyboard.type(' and more');
    await select(page, [2, 0]);
    await page.keyboard.type('Now ');
    await press(page, 'F9');
    expect((await lines(page))[0]).toMatch(/^see Now Alpha/);
    expect(await documentText(page)).not.toContain('Error!');
    expect(count(await savedXml(page), '<w:bookmarkStart')).toBe(1);

    /* One undo step each: the paste, and the cut. */
    await press(page, 'F9');
    expect(await documentText(page)).not.toContain('Error!');
});

test('a copy leaves the bookmark with the text it was copied from', async ({ context }) => {
    const page = await editorPage(context);
    await referred(page);
    await select(page, [1, 0], [2, 0]);
    await copyKeys(page, 'Alpha');
    await select(page, [3, 0]);
    await pasteKeys(page);
    expect(await lines(page)).toEqual(['see Alpha', 'Alpha', 'Beta', 'Alpha', 'end']);
    expect(count(await savedXml(page), '<w:bookmarkStart')).toBe(1);

    /* The copy says something else: the reference does not. */
    await select(page, [3, 0]);
    await page.keyboard.type('Another ');
    await press(page, 'F9');
    expect((await lines(page))[0]).toBe('see Alpha');
    await select(page, [1, 0]);
    await page.keyboard.type('The ');
    await press(page, 'F9');
    expect((await lines(page))[0]).toBe('see The Alpha');
});

test('text copied into another document brings its bookmark, once', async ({ context }) => {
    const from = await editorPage(context);
    await referred(from);
    await press(from, 'Control+a');
    await copyKeys(from, 'Alpha');
    const to = await editorPage(context);
    await pasteKeys(to);
    expect(count(await savedXml(to), '<w:bookmarkStart')).toBe(1);
    await press(to, 'F9');
    expect((await lines(to))[0]).toBe('see Alpha');
    await press(to, 'Control+End');
    await pasteKeys(to);
    expect(count(await savedXml(to), '<w:bookmarkStart')).toBe(1);
});
