import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #1239 — selected text dragged to another place, with the real mouse:
 * Playwright's events on the page's canvas -> `pointer.ts` -> `DROP_SELECTION`
 * -> engine. What is moved and what copied, one step to undo, what ends a drag,
 * and that a click on the selection and a drag after a double press are what
 * they were. `__dispatch` only opens the document and says where a letter is.
 * The rules of the model are in `drop_selection_tests.rs`. */

test.use({ viewport: { width: 1280, height: 900 } });

const DOC = 'one two three four\nfive six seven';
const utf8 = (s: string): number => new TextEncoder().encode(s).length;

interface Spot {
    x: number;
    y: number;
}

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

async function openText(page: Page, text: string): Promise<void> {
    const bytes = new TextEncoder().encode(text);
    const evt = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes,
        format: 'plain_text',
        name: 'drag.txt',
    });
    expect(evt.type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

/** The place in front of a byte of a paragraph, for the mouse. The bar of the
 *  caret lies on the side of the next letter: left of its place in text from
 *  the right, and an alef is hardly wider than the bar. */
async function spot(page: Page, block: number, offset: number, rtl = false): Promise<Spot> {
    const at = { path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset };
    const evt = await dispatch(page, {
        type: 'SET_SELECTION',
        range: { start: at, end: at },
        caret: at,
    });
    expect(evt.type).toBe('SELECTION_CHANGED');
    const box = await page.locator('.editor-page[data-page-index="0"] canvas').boundingBox();
    if (!box) throw new Error('page 0 has no canvas');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const { x, y, w, h } = evt.caret;
    return { x: box.x + (rtl ? x + w : x) / dpr, y: box.y + (y + h / 2) / dpr };
}

const between = (a: Spot, b: Spot): Spot => ({ x: (a.x + b.x) / 2, y: a.y });

const selectedText = (page: Page): Promise<string> =>
    page.evaluate(async () => {
        const clip = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return clip.type === 'CLIPBOARD_PAYLOAD' ? (clip.plain as string) : `<${clip.type}>`;
    });

const line = (page: Page): Locator => page.locator('.drop-caret');

/** The page of the example, `two` selected by a double click. */
async function twoSelected(page: Page): Promise<{ two: Spot; seven: Spot; five: Spot }> {
    await boot(page);
    await openText(page, DOC);
    const two = between(await spot(page, 0, 5), await spot(page, 0, 6));
    const seven = await spot(page, 1, 9);
    const five = await spot(page, 1, 0);
    await page.mouse.dblclick(two.x, two.y);
    await expect.poll(() => selectedText(page)).toBe('two ');
    return { two, seven, five };
}

async function drag(page: Page, from: Spot, to: Spot): Promise<void> {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 6 });
}

test('selected text goes to where the button comes up, in one step', async ({ page }) => {
    const { two, seven, five } = await twoSelected(page);
    await page.mouse.move(two.x, two.y);
    await page.mouse.down();
    await page.mouse.move(two.x + 3, two.y);
    await settle(page);
    await expect(line(page)).toHaveCount(0);

    /* The line stands where the text would go in, the selection stays. */
    await page.mouse.move(seven.x, seven.y, { steps: 6 });
    await expect(line(page)).toBeVisible();
    await expect
        .poll(async () => Math.abs(((await line(page).boundingBox())?.x ?? Infinity) - seven.x))
        .toBeLessThan(3);
    expect(await selectedText(page)).toBe('two ');
    await expect(page.locator('.selection-rect').first()).toBeVisible();
    /* Over the selection itself there is nowhere to go. */
    await page.mouse.move(two.x, two.y, { steps: 3 });
    await expect(line(page)).toHaveCount(0);
    await page.mouse.move(seven.x, seven.y, { steps: 3 });
    await page.mouse.up();

    await expect.poll(() => selectedText(page)).toBe('two ');
    await expect(line(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('one three four\nfive six two seven');
    await page.keyboard.press('Control+z');
    await expect.poll(() => documentText(page)).toBe(DOC);
    await page.keyboard.press('Control+y');
    await expect.poll(() => documentText(page)).toBe('one three four\nfive six two seven');
    expect(five.y).toBeGreaterThan(two.y);
});

test('with Ctrl it stays where it was too', async ({ page }) => {
    const { two, five } = await twoSelected(page);
    await drag(page, two, five);
    await expect(line(page)).toBeVisible();
    await page.keyboard.down('Control');
    await expect(page.locator('.editor-canvas--copies-text')).toHaveCount(1);
    await page.mouse.up();
    await page.keyboard.up('Control');
    await expect.poll(() => documentText(page)).toBe('one two three four\ntwo five six seven');
    await page.keyboard.press('Control+z');
    await expect.poll(() => documentText(page)).toBe(DOC);
});

test('Escape, another button and a place beside the page change nothing', async ({ page }) => {
    const { two, seven } = await twoSelected(page);
    const same = async (): Promise<void> => {
        await expect(line(page)).toHaveCount(0);
        await settle(page);
        expect(await selectedText(page)).toBe('two ');
    };
    await drag(page, two, seven);
    await expect(line(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(line(page)).toHaveCount(0);
    await page.mouse.move(seven.x - 5, seven.y);
    await page.mouse.up();
    await same();

    await drag(page, two, seven);
    await expect(line(page)).toBeVisible();
    await page.mouse.down({ button: 'middle' });
    await page.mouse.up({ button: 'middle' });
    await page.mouse.up();
    await same();

    /* The ribbon is no place for it. */
    await drag(page, two, { x: two.x, y: 5 });
    await expect(page.locator('.editor-canvas--no-drop')).toHaveCount(1);
    await page.mouse.up();
    await same();
    expect(await documentText(page)).toBe(DOC);
});

test('a click on the selection puts the caret there, when the button comes up', async ({
    page,
}) => {
    const { two } = await twoSelected(page);
    await page.mouse.move(two.x, two.y);
    await page.mouse.down();
    await settle(page);
    expect(await selectedText(page)).toBe('two ');
    await page.mouse.up();
    await expect.poll(() => selectedText(page)).toBe('');
    await page.keyboard.type('X');
    await expect
        .poll(() => documentText(page))
        .toMatch(/^one t(Xwo|wXo) three four\nfive six seven$/);
});

test('a drag after a double press on the selection goes on by words', async ({ page }) => {
    const { two } = await twoSelected(page);
    const four = await (async () => {
        const a = await spot(page, 0, 15);
        return between(a, await spot(page, 0, 16));
    })();
    await page.mouse.dblclick(two.x, two.y);
    await expect.poll(() => selectedText(page)).toBe('two ');
    await page.mouse.move(two.x, two.y);
    await page.mouse.down({ clickCount: 1 });
    await page.mouse.up({ clickCount: 1 });
    await page.mouse.down({ clickCount: 2 });
    await page.mouse.move(four.x, four.y, { steps: 4 });
    await page.mouse.up({ clickCount: 2 });
    await expect.poll(() => selectedText(page)).toBe('two three four');
    expect(await documentText(page)).toBe(DOC);
});

test('Arabic text is dragged like any other', async ({ page }) => {
    const [first, second] = ['ذهب الولد إلى المدرسة', 'مساء الخير'];
    await boot(page);
    await openText(page, `${first}\n${second}`);
    const word = first.indexOf('الولد');
    const boy = between(
        await spot(page, 0, utf8(first.slice(0, word + 2))),
        await spot(page, 0, utf8(first.slice(0, word + 3))),
    );
    const there = await spot(page, 1, utf8('مساء '), true);
    await page.mouse.dblclick(boy.x, boy.y);
    await expect.poll(() => selectedText(page)).toBe('الولد ');
    await drag(page, boy, there);
    await expect(line(page)).toBeVisible();
    await page.mouse.up();
    await expect.poll(() => documentText(page)).toBe('ذهب إلى المدرسة\nمساء الولد الخير');
    await page.keyboard.press('Control+z');
    await expect.poll(() => documentText(page)).toBe(`${first}\n${second}`);
});
