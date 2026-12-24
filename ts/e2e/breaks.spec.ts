import { test, expect, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { boot, burst, documentText, openTab, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { clickRect, insertPng, RED, textWithPictures, waitForImages } from './helpers/images';
import { expectNoMessage, toast } from './helpers/messages';
import { block, caretRectAt, client, inCell, openDocx, p, tbl } from './helpers/tables';

/* Issues #1041 / #871 - page and column breaks through the real keys and the
 * Layout tab's Breaks menu. Word for the web, measured on 24 December 2026:
 * Ctrl+Enter splits the paragraph and puts one that holds only the break
 * between the halves; in a table cell it does nothing and says nothing. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PAGE = '\f';

async function saved(page: Page): Promise<string[]> {
    await settle(page);
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return Array.from(evt.bytes as Uint8Array);
    });
    const xml = readZipEntry(new Uint8Array(bytes), 'word/document.xml');
    return xml.match(/<w:p[ >][\s\S]*?<\/w:p>/g) ?? [];
}

/** The document's plain text. A column break is a new line there, as a line
 *  break is (issue #1038); {@link separator} tells which it is. */
const lines = async (page: Page): Promise<string[]> => (await documentText(page)).split('\n');

const pages = (page: Page) => page.locator('.editor-page[data-page-index]');

/** The page card the caret is drawn on, and where on it (CSS px). */
async function caret(page: Page): Promise<{ page: number; x: number; y: number }> {
    await settle(page);
    return page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret')!;
        const card = el.closest<HTMLElement>('.editor-page')!;
        return {
            page: Number(card.dataset.pageIndex),
            x: parseFloat(el.style.left),
            y: parseFloat(el.style.top),
        };
    });
}

/** Open `body` and wait for `text`. */
async function open(page: Page, body: string, text: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'breaks.docx', storedDocx(documentXml(body)));
    await expect(page.locator('.a11y-mirror')).toContainText(text);
    await page.locator(INPUT).focus();
}

async function fromMenu(page: Page, name: RegExp): Promise<void> {
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Insert break' }).click();
    await page.getByRole('menuitem', { name }).click();
}

/** The breaks a screen reader finds in the text. */
const separator = (page: Page, name: string) =>
    page.locator('.a11y-mirror').getByRole('separator', { name, exact: true });

/** A page with two columns of 6 cm. */
const TWO_COLUMNS =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" ' +
    'w:header="720" w:footer="720" w:gutter="0"/><w:cols w:num="2" w:space="720"/></w:sectPr>';

test('Ctrl+Enter puts the break between the halves; the new page is formatted alone', async ({
    page,
}) => {
    await open(page, p('Alpha one two three four.') + p('Beta'), 'Beta');
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 10; i++) await page.keyboard.press('ArrowRight');
    const top = await caret(page);
    await page.keyboard.press('Control+Enter');
    await expect(pages(page)).toHaveCount(2);
    /* The rest opens the new page: no empty line above it. */
    expect(await caret(page)).toEqual({ page: 1, x: 96, y: top.y });
    /* A screen reader is told of it, once. */
    await expect(separator(page, 'Page break')).toHaveCount(1);
    await page.keyboard.press('Control+KeyE');
    await page.keyboard.type('X');
    const [head, line, tail] = await saved(page);
    expect(head).toContain('>Alpha one <');
    expect(line).toBe('<w:p><w:r><w:br w:type="page"/></w:r></w:p>');
    expect(tail).toMatch(/<w:jc w:val="center"\/>[\s\S]*>Xtwo three four\.</);
    expect(head).not.toContain('<w:jc');

    for (let i = 0; i < 3; i++) await page.keyboard.press('Control+KeyZ');
    await expect(pages(page)).toHaveCount(1);
    expect(await lines(page)).toEqual(['Alpha one two three four.', 'Beta']);
    for (let i = 0; i < 3; i++) await page.keyboard.press('Control+KeyY');
    expect(await lines(page)).toEqual(['Alpha one ', PAGE, 'Xtwo three four.', 'Beta']);
});

test('a column break goes on in the next column, from the key and from the menu', async ({
    page,
}) => {
    await open(page, p('first second third') + TWO_COLUMNS, 'third');
    await page.keyboard.press('Control+Home');
    const start = await caret(page);
    for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Control+Shift+Enter');
    const second = await caret(page);
    expect(second.page).toBe(0);
    expect(second.y).toBe(start.y);
    /* A column of (21 - 2 x 2.54 - 1.27) / 2 cm and the space behind it. */
    expect(second.x - start.x).toBeCloseTo((((11906 - 2880 - 720) / 2 + 720) / 1440) * 96, 0);
    await page.keyboard.type('X');
    expect(await lines(page)).toEqual(['first ', 'Xsecond third']);
    await expect(separator(page, 'Column break')).toHaveCount(1);

    await page.keyboard.press('Control+End');
    await fromMenu(page, /^Column Break/);
    expect((await caret(page)).page).toBe(1);
    await page.keyboard.press('Control+KeyZ');
    await fromMenu(page, /^Page Break/);
    expect((await caret(page)).page).toBe(1);
    expect(await lines(page)).toEqual(['first ', 'Xsecond third', PAGE, '']);
});

/* The commands carry no position: pressed before the engine answered the click,
 * the break is where the click put the caret. */
test('a break right behind a click goes to the click', async ({ page }) => {
    await open(page, p('first line') + p('second line'), 'second line');
    const at = await caretRectAt(page, block(1), 6);
    await caretRectAt(page, block(0), 0);
    await settle(page);
    await burst(page, [
        { pointerdown: { x: at.x, y: at.y + at.h / 2 } },
        { pointerup: true },
        { key: 'Enter', code: 'Enter', ctrl: true },
        'X',
    ]);
    expect(await lines(page)).toEqual(['first line', 'second', PAGE, 'X line']);
});

/* Ctrl+Shift+Enter splits the table there (`split-table.spec.ts`). */
test('in a table cell Ctrl+Enter does nothing and says nothing', async ({ page }) => {
    await open(page, tbl([4000], [[p('cell')]]) + p('after'), 'after');
    await caretRectAt(page, inCell(block(0), 0, 0), 2);
    const before = await saved(page);
    await page.keyboard.press('Control+Enter');
    expect(await saved(page)).toEqual(before);
    await expectNoMessage(toast(page));
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Insert break' }).click();
    for (const name of [/^Page Break/, /^Column Break/]) {
        const entry = page.getByRole('menuitem', { name });
        await expect(entry).toBeDisabled();
        await expect(entry).toHaveAttribute('title', /inside a table/);
    }
});

/* Issue #1024 - the engine's caret is where it was before the click on the
 * picture; the break goes behind the picture. */
test('with a picture selected a break goes behind it', async ({ page }) => {
    for (const how of ['key', 'menu'] as const) {
        await open(page, p('above') + p('below'), 'below');
        await page.keyboard.press('Control+End');
        await insertPng(page, RED);
        const [picture] = await waitForImages(page, 1);
        await page.keyboard.press('Control+Home');
        await settle(page);
        await clickRect(page, picture!.rect);
        if (how === 'key') await page.keyboard.press('Control+Enter');
        else await fromMenu(page, /^Page Break/);
        await settle(page);
        expect((await textWithPictures(page)).split('\n'), how).toEqual([
            'above',
            'below\uFFFC',
            PAGE,
            '',
        ]);
    }
});

test('copied breaks are pasted as breaks', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page, p('one two') + TWO_COLUMNS, 'one two');
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Control+Shift+Enter');
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Control+Enter');
    await page.keyboard.type('three');
    await page.keyboard.press('Control+KeyA');
    await copied(page, () => page.keyboard.press('Control+KeyC'));
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+KeyV');
    const text = ['one ', 'two', PAGE, 'three'];
    await expect.poll(() => lines(page)).toEqual([...text, ...text]);
    await expect(separator(page, 'Column break')).toHaveCount(2);
});

test('a click on the text behind a break finds it', async ({ page }) => {
    await open(page, p('one two') + TWO_COLUMNS, 'one two');
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Control+Shift+Enter');
    const behind = await caretRectAt(page, block(0), 5);
    await page.keyboard.press('Control+Home');
    const at = await client(page, behind.x + 2, behind.y + behind.h / 2);
    await page.mouse.click(at.x, at.y);
    await page.keyboard.type('X');
    expect(await lines(page)).toEqual(['one ', 'Xtwo']);
    await expect(separator(page, 'Column break')).toHaveCount(1);
});
