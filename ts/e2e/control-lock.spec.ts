import { expect, test, type Locator, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { partXml, saveThroughFileMenu } from './helpers/review';
import {
    block,
    caretRectAt,
    client,
    inCell,
    openDocx,
    p,
    pickTableSize,
    tbl,
    type Step,
} from './helpers/tables';

/* Issue #1045 - the locked content of a content control stays as it is,
 * whatever tool or key asks: the tools that would change it are closed and say
 * why, a key or a table command is answered with the reason, and the file is
 * the one that was opened. Free content beside it takes everything.
 *
 * Every step under test is a real click on the page canvas, a real key or a
 * click on the real tool; `__dispatch` only measures where a character is. */

const sdt = (id: number, title: string, content: string): string =>
    `<w:sdt><w:sdtPr><w:alias w:val="${title}"/><w:id w:val="${id}"/>` +
    `<w:lock w:val="contentLocked"/></w:sdtPr><w:sdtContent>${content}</w:sdtContent></w:sdt>`;
const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;

const FREE = 0;
const TERMS = 1;
const LINE = 3;
const ROWS = 4;
const HELD = 6;

const DOC =
    p('Free line') +
    sdt(1, 'Terms', p('First term') + p('Second term')) +
    `<w:p>${run('Read: ')}${sdt(2, 'Words', run('fixed words'))}${run(' and more')}</w:p>` +
    tbl([3000, 3000], [
        [p('a1'), p('a2')],
        [p('b1'), p('b2')],
    ]).replace(/(<w:tr>(?:(?!<w:tr>).)*<\/w:tr>)(?=<\/w:tbl>)/, (row) => sdt(3, 'Fixed row', row)) +
    p('Between') +
    sdt(4, 'Whole table', tbl([3000], [[p('x1')], [p('x2')]])) +
    p('End');

const CONTENT = 'Not available: the content of this control is locked';
const TABLE = 'Not available: this table is in a control whose content is locked';

async function open(page: Page): Promise<string> {
    await boot(page);
    await openDocx(page, 'locks.docx', storedDocx(documentXml(DOC)));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Between');
    return xml(page);
}

const xml = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

/** Where the character `at` of the paragraph at `steps` is, in client px. */
async function spot(page: Page, steps: Step[], at: number): Promise<{ x: number; y: number }> {
    const r = await caretRectAt(page, steps, at);
    const c = await client(page, r.x, r.y + r.h / 2);
    return { x: c.x + 3, y: c.y };
}

async function clickIn(page: Page, steps: Step[], at = 1): Promise<void> {
    const to = await spot(page, steps, at);
    /* The measuring moved the caret: it must not be what the click finds. */
    await caretRectAt(page, block(7), 0);
    await page.mouse.click(to.x, to.y);
    await settle(page);
}

const toast = (page: Page): Locator => page.locator('.nge-toast');

/** The tools of the Home and Insert tabs that change the text at the caret. */
const TOOLS = [
    ['Home', 'Bold'],
    ['Home', 'Align center'],
    ['Home', 'Bulleted list'],
    ['Home', 'Right to left'],
    ['Insert', 'Link'],
    ['Insert', 'Horizontal line'],
    ['Insert', 'Insert table'],
] as const;

test('the tools are closed in locked content and say why, and open beside it', async ({ page }) => {
    test.setTimeout(90_000);
    const before = await open(page);
    for (const [at, offset] of [
        [block(TERMS), 3],
        [block(TERMS + 1), 3],
        [block(LINE), 9],
    ] as const) {
        await clickIn(page, at, offset);
        for (const [tab, name] of TOOLS) {
            const tool = await ribbonTool(page, tab, name);
            await expect(tool, name).toBeDisabled();
            await expect(tool, name).toHaveAttribute('title', CONTENT);
        }
    }
    /* The keys have no button to close: they are answered. */
    await page.keyboard.press('ControlOrMeta+e');
    await expect(toast(page)).toContainText('content of this control is locked');
    await page.keyboard.press('ControlOrMeta+b');
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await xml(page)).toBe(before);

    /* Text beside the control in the same line, and another line. */
    for (const [at, offset] of [
        [block(LINE), 2],
        [block(FREE), 3],
    ] as const) {
        await clickIn(page, at, offset);
        for (const [tab, name] of TOOLS) {
            await expect(await ribbonTool(page, tab, name), name).toBeEnabled();
        }
    }
    await (await ribbonTool(page, 'Home', 'Align center')).click();
    await settle(page);
    expect(await xml(page)).toBe(
        before.replace('<w:p><w:r><w:t xml:space="preserve">Free line', '<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t xml:space="preserve">Free line'),
    );
});

test('a selection across locked content changes nothing of it', async ({ page }) => {
    test.setTimeout(90_000);
    const before = await open(page);
    await clickIn(page, block(FREE), 2);
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    /* No control is around the whole text, so the button is open; the engine
       says what is in the way. */
    await (await ribbonTool(page, 'Home', 'Align center')).click();
    await expect(toast(page)).toContainText('content of this control is locked');
    await page.keyboard.press('ControlOrMeta+b');
    await settle(page);
    expect(await xml(page)).toBe(before);
});

test('a locked row stays in its table and a locked table as it is', async ({ page }) => {
    test.setTimeout(90_000);
    const before = await open(page);
    const table = block(ROWS);
    const tool = (name: string) => page.locator('.nge-ribbon').getByRole('button', { name, exact: true });
    const remove = async (what: string): Promise<void> => {
        await openTab(page, 'Table');
        await tool('Delete').click();
        await page.getByRole('menuitem', { name: what, exact: true }).click();
        await settle(page);
    };

    await clickIn(page, inCell(table, 1, 0));
    /* The table is not locked, a row of it is: the engine answers. */
    await remove('Delete column');
    await expect(toast(page)).toContainText('content of this control is locked');
    expect(await xml(page)).toBe(before);

    /* The row above is free: under it comes one more, and it can go. */
    await clickIn(page, inCell(table, 0, 0));
    await openTab(page, 'Table');
    await tool('Insert row above').click();
    await settle(page);
    const rows = (x: string): number => x.match(/<w:tr[ >]/g)!.length;
    expect(rows(await xml(page))).toBe(rows(before) + 1);
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(await xml(page)).toBe(before);

    /* A control around the whole table holds everything about it. */
    await clickIn(page, inCell(block(HELD), 0, 0));
    await openTab(page, 'Table');
    for (const name of ['Table design', 'Table layout', 'Insert row above', 'Insert column right', 'Delete']) {
        await expect(tool(name), name).toBeDisabled();
        await expect(tool(name), name).toHaveAttribute('title', TABLE);
    }
    /* A key is answered by the engine. */
    await page.keyboard.press('Home');
    await page.keyboard.press('Delete');
    await expect(toast(page)).toContainText('content of this control is locked');
    expect(await xml(page)).toBe(before);
});

test('Insert Table at the edge of a control puts the table into it', async ({ page }) => {
    await boot(page);
    const free = sdt(1, 'Terms', p('First term') + p('Second term')).replace(
        '<w:lock w:val="contentLocked"/>',
        '',
    );
    await openDocx(page, 'edge.docx', storedDocx(documentXml(p('Above') + free + p('Below') + p(''))));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Below');
    for (const [idx, key, places] of [
        [1, 'Home', '<w:tbl>First term Second term'],
        [2, 'End', 'First term Second term <w:tbl>'],
    ] as const) {
        const to = await spot(page, block(idx), 2);
        await page.mouse.click(to.x, to.y);
        await page.keyboard.press(key);
        await pickTableSize(page, 2, 2);
        await settle(page);
        const saved = await xml(page);
        const inside = saved.slice(saved.indexOf('<w:sdtContent>'), saved.lastIndexOf('</w:sdtContent>'));
        const words = [...inside.matchAll(/<w:tbl>|First term|Second term/g)].map((m) => m[0]);
        expect(words, key).toEqual(places.match(/<w:tbl>|First term|Second term/g));
        await page.keyboard.press('ControlOrMeta+z');
        await settle(page);
    }
});
