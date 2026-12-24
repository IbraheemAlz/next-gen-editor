/* Issue #1155 - one chooses a font, a zoom or a language and types on: the
 * letters belong to the document. They went nowhere, or chose another zoom.
 *
 * The lists are the browser's own, opened and used as one does. */
import { expect, test, type Locator, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, inCell, openDocx, p, tbl } from './helpers/tables';

const INPUT = 'textarea[data-nge-hidden-input]';
const list = (page: Page, name: string): Locator => page.getByRole('combobox', { name });

/** Two lines, the caret behind the first word of the first. */
async function open(page: Page): Promise<void> {
    await boot(page);
    const body = p('first line') + p('second line');
    await openDocx(page, 'lines.docx', storedDocx(documentXml(body)));
    await openTab(page, 'Home');
    await click(page, block(0), 5);
}

async function click(page: Page, line: ReturnType<typeof block>, at: number): Promise<void> {
    const r = await caretRectAt(page, line, at);
    const c = await client(page, r.x, r.y + r.h / 2);
    await page.mouse.click(c.x, c.y);
    await settle(page);
}

const isOpen = (el: Locator) => el.evaluate((node) => node.matches(':open'));

for (const [name, what] of [
    ['Font family', 'font'],
    ['Zoom level', 'zoom'],
    ['Language', 'language'],
] as const) {
    test(`after choosing a ${what} one types on in the document`, async ({ page }) => {
        await open(page);
        const el = list(page, name);
        const before = await el.inputValue();
        const typesOn = async (letter: string): Promise<void> => {
            await expect(page.locator(INPUT)).toBeFocused();
            await page.keyboard.type(letter);
            await settle(page);
        };

        await el.click();
        await expect.poll(() => isOpen(el)).toBe(true);
        await page.keyboard.press('ArrowDown');
        await page.keyboard.press('Enter');
        await expect(el).not.toHaveValue(before);
        const chosen = await el.inputValue();
        await typesOn('5');
        await expect(el).toHaveValue(chosen);

        /* The same one again, and none. */
        for (const [key, letter] of [
            ['Enter', '6'],
            ['Escape', '7'],
        ] as const) {
            await el.click();
            await expect.poll(() => isOpen(el)).toBe(true);
            await page.keyboard.press(key);
            await expect.poll(() => isOpen(el)).toBe(false);
            await typesOn(letter);
        }
        await expect(el).toHaveValue(chosen);
        expect(await documentText(page)).toBe('first567 line\nsecond line');
    });

    test(`the ${what} list keeps the keys while they step through it closed`, async ({ page }) => {
        await open(page);
        const el = list(page, name);
        await el.focus();
        const seen = new Set([await el.inputValue()]);
        for (let i = 0; i < 2; i++) {
            await page.keyboard.press('ArrowDown');
            await settle(page);
            await expect(el).toBeFocused();
            seen.add(await el.inputValue());
        }
        expect(seen.size, 'three different ones').toBe(3);
        await page.keyboard.press('Enter');
        await expect(page.locator(INPUT)).toBeFocused();
        await page.keyboard.type('!');
        expect(await documentText(page)).toBe('first! line\nsecond line');
    });
}

test('a size: picked from the list of the box, stepped, typed', async ({ page }) => {
    await open(page);
    const size = page.getByRole('spinbutton', { name: 'Font size' });
    const doc = page.locator(INPUT);

    /* The browser draws the list of such a box outside the page, where no
       test can click. What a choice does to the page is this. */
    await size.click();
    await size.evaluate((el: HTMLInputElement) => {
        el.value = '18';
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await expect(doc).toBeFocused();
    await page.keyboard.type('5');
    await settle(page);
    await expect(size).toHaveValue('18');

    /* One goes on stepping, with the keys and with the arrows of the box. */
    await size.focus();
    await page.keyboard.press('ArrowUp');
    await settle(page);
    await expect(size).toBeFocused();
    await expect(size).toHaveValue('19');
    const box = (await size.boundingBox())!;
    await size.hover();
    await page.mouse.click(box.x + box.width - 5, box.y + box.height / 2 - 4);
    await settle(page);
    await expect(size).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(doc).toBeFocused();
    await page.keyboard.type('6');
    expect(await documentText(page)).toBe('first56 line\nsecond line');
});

test('a menu opened with the mouse, however it closes', async ({ page }) => {
    await open(page);
    const menu = page.getByRole('menu');
    const styles = page.locator('.nge-styles__trigger');
    const file = page.locator('.nge-fm__trigger');
    const settings = page.locator('.nge-statusbar').getByRole('button', { name: 'Settings' });
    let typed = '';
    for (const [trigger, close] of [
        [styles, () => page.keyboard.press('Escape')],
        [styles, () => page.keyboard.press('Enter')],
        [styles, () => styles.click()],
        [styles, () => menu.getByRole('menuitemradio', { name: 'Normal' }).click()],
        [file, () => page.keyboard.press('Escape')],
        [settings, () => page.keyboard.press('Escape')],
    ] as const) {
        await trigger.click();
        await expect(menu).toBeVisible();
        await close();
        await expect(menu).toHaveCount(0);
        await expect(page.locator(INPUT)).toBeFocused();
        const letter = 'abcdef'[typed.length]!;
        await page.keyboard.type(letter);
        typed += letter;
    }
    expect(await documentText(page)).toBe(`first${typed} line\nsecond line`);
});

/* The button one stood on goes with the tab. */
test('what ends its own tab, done with the keys, leaves one in the document', async ({ page }) => {
    await boot(page);
    const body = p('before') + tbl([3000], [[p('cell')]]) + p('after');
    await openDocx(page, 'table.docx', storedDocx(documentXml(body)));
    await click(page, inCell(block(1), 0, 0), 1);
    await (await ribbonTool(page, 'Table', 'Delete')).press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: 'Delete table' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('tab', { name: 'Table' })).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();

    await (await ribbonTool(page, 'Insert', 'Edit header')).click();
    await settle(page);
    /* A ticked box is a switch: one types on in the header. */
    const first = page.getByRole('checkbox', { name: 'Different first page' });
    await openTab(page, 'Header & Footer');
    await page.getByText('Different first page').click();
    await expect(first).toBeChecked();
    await expect(page.locator(INPUT)).toBeFocused();
    await first.click();
    await expect(first).not.toBeChecked();
    await expect(page.locator(INPUT)).toBeFocused();
    await first.focus();
    await page.keyboard.press('Space');
    await expect(first).toBeChecked();
    await expect(first).toBeFocused();

    const close = await ribbonTool(page, 'Header & Footer', 'Close header/footer editing');
    await close.press('Enter');
    await expect(page.getByRole('tab', { name: 'Header & Footer' })).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('x');
    expect(await documentText(page)).toContain('x');
});

test('a font whose file is on its way: the text is in it, and only that text', async ({ page }) => {
    let send = (): void => undefined;
    const held = new Promise<void>((resolve) => (send = resolve));
    await page.route('**/fonts/Cairo-Regular.ttf', async (route) => {
        await held;
        await route.continue();
    });
    await open(page);
    await list(page, 'Font family').selectOption('cairo');
    await page.keyboard.type(' typed');
    await expect(list(page, 'Font family')).toHaveValue('cairo');
    const caretX = () => page.locator('.caret').evaluate((el) => (el as HTMLElement).style.left);
    await settle(page);
    const stoodIn = await caretX();
    send();
    await expect.poll(caretX, 'the line is laid out in the font').not.toBe(stoodIn);

    await click(page, block(1), 6);
    await page.keyboard.type(' too');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    const runs = [...xml.matchAll(/<w:r>(.*?)<\/w:r>/gs)].map(([, run]) => run!);
    expect(runs.filter((run) => /cairo/i.test(run)).map((run) => run.replace(/<.*?>/g, ''))).toEqual(
        [' typed'],
    );
});

test('a chosen font that does not come is named, and comes when it can', async ({ page }) => {
    let there = false;
    await page.route('**/fonts/Cairo-Regular.ttf', (route) =>
        there ? route.continue() : route.abort(),
    );
    await open(page);
    await list(page, 'Font family').selectOption('cairo');
    await page.keyboard.type(' typed');
    const notice = page.getByRole('alert').filter({ hasText: 'Cairo' });
    await expect(notice).toBeVisible();
    there = true;
    await page.evaluate(() => window.dispatchEvent(new Event('online')));
    await expect(notice).toHaveCount(0);
    expect(await documentText(page)).toBe('first typed line\nsecond line');
});

/* Its button is gone with it, and nobody has the keys. */
test('a notice dismissed with the keys leaves the next letter to the document', async ({ page }) => {
    await page.route('**/fonts/Cairo-Regular.ttf', (route) => route.abort());
    await open(page);
    await list(page, 'Font family').selectOption('cairo');
    const notice = page.getByRole('alert').filter({ hasText: 'Cairo' });
    await notice.getByRole('button', { name: /^Dismiss/ }).press('Enter');
    await expect(notice).toHaveCount(0);
    await expect(page.locator('body')).toBeFocused();
    await page.keyboard.type(' typed');
    expect(await documentText(page)).toBe('first typed line\nsecond line');
});
