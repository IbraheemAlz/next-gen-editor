import { expect, test, type Page } from '@playwright/test';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import {
    decideAll,
    openThroughFileMenu,
    partXml,
    saveThroughFileMenu,
    setTracking,
} from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #273 - Enter inside a content control: the new line is in the control
 * too, a control beside other text becomes one in each line, one that holds a
 * single line keeps it; Backspace, Undo and Reject give back the file that was
 * opened.
 *
 * Every step is a real click or key; `__dispatch` only measures where a
 * character is. */

const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const sdt = (id: number, title: string, content: string, kind = ''): string =>
    `<w:sdt><w:sdtPr><w:alias w:val="${title}"/><w:id w:val="${id}"/>${kind}</w:sdtPr>` +
    `<w:sdtContent>${content}</w:sdtContent></w:sdt>`;
const line = (content: string): string => `<w:p>${content}</w:p>`;

const TERMS = line(sdt(1, 'Terms', run('First second')));
const NAME = line(run('Name: ') + sdt(2, 'Name', run('Ann Smith')) + run(' (staff)'));
const CODE = line(run('Code: ') + sdt(3, 'Code', run('AB12'), '<w:text/>'));
const DOC = TERMS + NAME + CODE + line(run('End'));

const frame = (page: Page) => page.locator('.nge-content-control__frame');
const title = (page: Page) => page.locator('.nge-content-control__title');

async function open(page: Page): Promise<string> {
    await boot(page);
    await openDocx(page, 'controls.docx', storedDocx(documentXml(DOC)));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('End');
    return xml(page);
}

const xml = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

async function clickIn(page: Page, idx: number, at: number): Promise<void> {
    const r = await caretRectAt(page, block(idx), at);
    const to = await client(page, r.x, r.y + r.h / 2);
    /* The measuring moved the caret: it must not be what the click finds. */
    await caretRectAt(page, block(3), 0);
    await page.mouse.click(to.x, to.y);
    await settle(page);
}

test('Enter in a control gives it a second line, Backspace takes it back', async ({ page }) => {
    const before = await open(page);
    await clickIn(page, 0, 'First'.length);
    await expect(title(page)).toHaveText('Terms');
    const one = (await frame(page).boundingBox())!;
    await page.keyboard.press('Enter');
    await page.keyboard.type('and');
    await settle(page);
    /* The frame is around both lines, and so is the control in the file. */
    await expect(title(page)).toHaveText('Terms');
    const two = (await frame(page).boundingBox())!;
    expect(two.height).toBeGreaterThan(one.height * 1.7);
    const both = line(run('First')) + line(run('and second'));
    expect(await xml(page)).toBe(before.replace(TERMS, sdt(1, 'Terms', both)));

    for (let i = 0; i < 'and'.length + 1; i++) await page.keyboard.press('Backspace');
    await settle(page);
    expect(await xml(page)).toBe(before);
});

test('a control beside other text becomes one in each line', async ({ page }) => {
    const before = await open(page);
    await clickIn(page, 1, 'Name: Ann'.length);
    await page.keyboard.press('Enter');
    await settle(page);
    const saved = await saveThroughFileMenu(page);
    const parts = partXml(saved, 'word/document.xml');
    const second = parts.slice(0, parts.indexOf(' (staff)')).split('<w:p>').pop() ?? '';
    const id = /<w:id w:val="(\d+)"/.exec(second)?.[1] ?? '';
    expect(Number(id)).toBeGreaterThan(3);
    const lines =
        line(run('Name: ') + sdt(2, 'Name', run('Ann'))) +
        line(sdt(Number(id), 'Name', run(' Smith')) + run(' (staff)'));
    expect(parts).toBe(before.replace(NAME, lines));

    /* Both are controls after the file is opened again. */
    await openThroughFileMenu(page, saved);
    for (const [idx, at] of [
        [1, 'Name: An'.length],
        [2, ' Smi'.length],
    ] as const) {
        await clickIn(page, idx, at);
        await expect(title(page)).toHaveText('Name');
    }
});

test('a control of one line keeps it', async ({ page }) => {
    const before = await open(page);
    await clickIn(page, 2, 'Code: AB'.length);
    await expect(title(page)).toHaveText('Code');
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await xml(page)).toBe(before);
});

test('in review mode the new lines are recorded, and rejecting them gives the file back', async ({
    page,
}) => {
    const before = await open(page);
    await setTracking(page, true);
    await clickIn(page, 0, 'First'.length);
    await page.keyboard.press('Enter');
    await clickIn(page, 2, 'Name: Ann'.length);
    await page.keyboard.press('Enter');
    await settle(page);
    expect((await xml(page)).match(/<w:pPr><w:rPr><w:ins /g)).toHaveLength(2);
    await decideAll(page, 'Reject');
    await setTracking(page, false);
    expect(await xml(page)).toBe(before);
});
