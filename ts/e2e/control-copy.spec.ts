import { expect, test, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #1088 - a content control that is copied with something beside it is
 * a second control where it is pasted, with an id of its own; a cut one is
 * moved; both also into another document. A part of its text is text. Other
 * programs get its text.
 *
 * Every step is a real click or key; `__dispatch` only measures where a
 * character is. */

const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const sdt = (id: number, title: string, content: string, kind = ''): string =>
    `<w:sdt><w:sdtPr><w:alias w:val="${title}"/><w:id w:val="${id}"/>${kind}</w:sdtPr>` +
    `<w:sdtContent>${content}</w:sdtContent></w:sdt>`;
const line = (content: string): string => `<w:p>${content}</w:p>`;

const PLACE =
    '<w:dropDownList><w:listItem w:displayText="Riyadh" w:value="r"/>' +
    '<w:listItem w:displayText="Jeddah" w:value="j"/></w:dropDownList>';
const DOC =
    line(run('Dear ') + sdt(11, 'Client', run('Ann')) + run(', hello')) +
    line(run('Place: ') + sdt(12, 'Place', run('Riyadh'), PLACE) + run('.')) +
    line(run('End'));
const DEAR = 0;
const WHERE = 1;
const END = 2;

const title = (page: Page) => page.locator('.nge-content-control__title');
const xml = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');
const ids = (part: string): string[] =>
    [...part.matchAll(/<w:id w:val="(\d+)"/g)].map((m) => m[1] ?? '');

async function open(page: Page, body: string, says: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'controls.docx', storedDocx(documentXml(body)));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain(says);
}

async function clickIn(page: Page, idx: number, at: number): Promise<void> {
    const r = await caretRectAt(page, block(idx), at);
    const to = await client(page, r.x, r.y + r.h / 2);
    /* The measuring moved the caret: it must not be what the click finds. */
    await caretRectAt(page, block(0), 0);
    await page.mouse.click(to.x, to.y);
    await settle(page);
}

/** Select the characters `from..to` of a line, from a click with Shift. */
async function drag(page: Page, idx: number, from: number, to: number): Promise<void> {
    await clickIn(page, idx, from);
    for (let i = from; i < to; i++) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
}

async function paste(page: Page): Promise<void> {
    await page.keyboard.press('Control+v');
    await settle(page);
}

test.beforeEach(async ({ context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
});

test('a copied control is a second one, and its text is what other programs get', async ({
    page,
}) => {
    await open(page, DOC, 'End');
    const before = await xml(page);
    await drag(page, DEAR, 'Dea'.length, 'Dear Ann, h'.length);
    const clip = await copied(page, () => page.keyboard.press('Control+c'));
    expect(clip['text/plain']).toBe('r Ann, h');
    await clickIn(page, END, 'End'.length);
    await paste(page);
    await expect.poll(() => documentText(page)).toContain('Endr Ann, h');

    const saved = await saveThroughFileMenu(page);
    const after = partXml(saved, 'word/document.xml');
    const [first, , second, ...more] = ids(after);
    expect([first, more]).toEqual(['11', []]);
    expect(second).not.toBe('11');
    const copy = sdt(Number(second), 'Client', run('Ann'));
    expect(after).toContain(copy);

    /* Both are controls, here and after the file is opened again. */
    for (const again of [false, true]) {
        if (again) await openThroughFileMenu(page, saved);
        await clickIn(page, END, 'Endr An'.length);
        await expect(title(page)).toHaveText('Client');
    }
    await clickIn(page, END, 'Endr An'.length);
    await page.keyboard.type('n');
    await settle(page);
    expect(await xml(page)).toContain(sdt(Number(second), 'Client', run('Annn')));
    expect(before).toContain(sdt(11, 'Client', run('Ann')));
});

test('a cut control is moved with its value, in one step', async ({ page }) => {
    await open(page, DOC, 'End');
    const before = await xml(page);
    await drag(page, WHERE, 'Place:'.length, 'Place: Riyadh.'.length);
    await copied(page, () => page.keyboard.press('Control+x'));
    await expect.poll(() => documentText(page)).not.toContain('Riyadh');
    await clickIn(page, END, 0);
    await paste(page);
    await expect.poll(() => documentText(page)).toContain('Riyadh.End');
    const after = await xml(page);
    expect(ids(after)).toEqual(['11', '12']);
    expect(after).toContain(sdt(12, 'Place', run('Riyadh'), PLACE) + run('.End'));
    /* It is a list still. */
    await clickIn(page, END, ' Riy'.length);
    await expect(page.getByRole('button', { name: 'Choose an item: Place' })).toBeVisible();

    await page.keyboard.press('Control+z');
    await settle(page);
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await xml(page)).toBe(before);
});

test('a control goes into another document, a part of one is text', async ({ context }) => {
    const a = await context.newPage();
    await open(a, DOC, 'End');
    await drag(a, WHERE, 'Place:'.length, 'Place: Riyadh.'.length);
    await copied(a, () => a.keyboard.press('Control+c'));

    const b = await context.newPage();
    await open(b, line(run('Other')), 'Other');
    await clickIn(b, 0, 'Other'.length);
    await paste(b);
    await expect.poll(() => documentText(b)).toContain('Other Riyadh.');
    expect(await xml(b)).toContain(sdt(12, 'Place', run('Riyadh'), PLACE));
    await clickIn(b, 0, 'Other Riy'.length);
    await expect(title(b)).toHaveText('Place');

    await a.bringToFront();
    await drag(a, DEAR, 'Dear A'.length, 'Dear Ann, h'.length);
    await copied(a, () => a.keyboard.press('Control+c'));
    await b.bringToFront();
    await clickIn(b, 0, 0);
    await paste(b);
    await expect.poll(() => documentText(b)).toContain('nn, hOther');
    expect(ids(await xml(b))).toEqual(['12']);
});
