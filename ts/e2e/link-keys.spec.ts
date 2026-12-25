/* Issues #891 / #1092 — a link is followed from the keyboard; a click on one
 * shows what the document says about it and where it leads, a pointer that only
 * rests on it shows nothing: the real keys, the real mouse. No test loads a real
 * site. */
import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { replyTo } from './helpers/replies';
import { block, caretRectAt, client, openDocx, p } from './helpers/tables';

const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const field = (kind: string): string => `<w:r><w:fldChar w:fldCharType="${kind}"/></w:r>`;
const link = (code: string, text: string): string =>
    `${field('begin')}<w:r><w:instrText xml:space="preserve"> HYPERLINK ${code} </w:instrText></w:r>` +
    `${field('separate')}${run(text)}${field('end')}`;

const TEXT = 'See outside, unsafe or here.';
const BODY =
    `<w:p>${run('See ')}${link('"https://example.com/x?y=1" \\o "The manual"', 'outside')}${run(', ')}` +
    `${link('"javascript:alert(1)"', 'unsafe')}${run(' or ')}${link('\\l "Goal"', 'here')}${run('.')}</w:p>` +
    p('between') +
    `<w:p><w:bookmarkStart w:id="1" w:name="Goal"/>${run('The goal')}<w:bookmarkEnd w:id="1"/></w:p>`;

async function open(page: Page): Promise<void> {
    await boot(page);
    await openDocx(page, 'links.docx', storedDocx(documentXml(BODY)));
    await expect.poll(() => documentText(page)).toBe(`${TEXT}\nbetween\nThe goal`);
    await page.evaluate(() => {
        (window as any).__opened = [];
        window.open = (...args: unknown[]) => {
            (window as any).__opened.push(args);
            return null;
        };
    });
}

const opened = (page: Page) => page.evaluate(() => (window as any).__opened as unknown[][]);
const card = (page: Page) => page.locator('.nge-linkcard');
const tip = (page: Page) => page.getByRole('tooltip');

/** Client px of a point just inside the character at `offset` of the first
 *  paragraph; the caret goes there. */
async function at(page: Page, offset: number): Promise<{ x: number; y: number }> {
    const r = await caretRectAt(page, block(0), offset);
    await settle(page);
    return client(page, r.x + 1, r.y + r.h / 2);
}

test('Alt+Enter follows the link the caret is in', async ({ page }) => {
    await open(page);
    await caretRectAt(page, block(0), 0);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    /* Outside a link the key does nothing, and types nothing. */
    await page.keyboard.press('Alt+Enter');
    await settle(page);
    expect(await opened(page)).toEqual([]);

    /* Pressed right behind the arrows that bring the caret in. */
    for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Alt+Enter');
    await expect
        .poll(() => opened(page))
        .toEqual([['https://example.com/x?y=1', '_blank', 'noopener,noreferrer']]);

    /* One that no editor opens stays closed, and the card says why. */
    await caretRectAt(page, block(0), TEXT.indexOf('unsafe') + 2);
    await page.keyboard.press('Alt+Enter');
    await expect(card(page)).toContainText('cannot be opened');
    await expect(card(page)).toContainText('javascript:alert(1)');
    expect(await opened(page)).toHaveLength(1);
    await page.keyboard.press('Escape');
    await expect(card(page)).toHaveCount(0);

    /* A place in the document takes the caret there. */
    await caretRectAt(page, block(0), TEXT.indexOf('here') + 2);
    await page.keyboard.press('Alt+Enter');
    await page.waitForFunction(() => (window as any).__paintIdle);
    await settle(page);
    await page.keyboard.type('X');
    expect(await documentText(page)).toBe(`${TEXT}\nbetween\nXThe goal`);
});

test('a click shows the tip of the link and its address, resting on it shows nothing', async ({
    page,
}) => {
    await open(page);
    const outside = await at(page, 6);
    const unsafe = await at(page, TEXT.indexOf('unsafe') + 2);
    const here = await at(page, TEXT.indexOf('here') + 2);

    /* The rest is long enough for the engine to have been asked. */
    await page.mouse.move(outside.x, outside.y);
    await replyTo(page, ['RESOLVE_LINK_AT_POINT'], () => page.mouse.move(outside.x + 3, outside.y));
    await settle(page);
    await expect(tip(page)).toHaveCount(0);

    await page.mouse.click(outside.x, outside.y);
    await expect(card(page).locator('.nge-linkcard__tip')).toHaveText('The manual');
    await expect(card(page)).toContainText('https://example.com/x?y=1');
    /* A link the document says nothing about has only its address. */
    await page.mouse.click(unsafe.x, unsafe.y);
    await expect(card(page)).toContainText('cannot be opened');
    await expect(card(page).locator('.nge-linkcard__tip')).toHaveCount(0);
    await page.mouse.click(here.x, here.y);
    await expect(card(page)).toContainText('The goal');
    await expect(tip(page)).toHaveCount(0);
    expect(await opened(page)).toEqual([]);
});
