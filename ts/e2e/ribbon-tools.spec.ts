import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { clickRect, GREEN, images, insertPng, waitForImages } from './helpers/images';
import { partXml, saveThroughFileMenu } from './helpers/review';

/* Issue #863 - the controls that came with the ribbon, each through its real
 * button or box: turning the page and choosing its paper, the indent boxes, the
 * steps of the font size, emoji, Cut / Copy / Paste as buttons, the size of a
 * picture, the column with the comments, dark controls, the ruler. What they
 * did to the document is read from the saved file or the page's geometry. */

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const pageSize = async (page: Page) => {
    const box = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    return { width: Math.round(box.width), height: Math.round(box.height) };
};

/** A document holding just `text`, the caret behind it. */
async function start(page: Page, text = ''): Promise<void> {
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await page.keyboard.type(text);
    await settle(page);
}

const savedDocument = async (page: Page) =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

async function undo(page: Page): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
}

test('Orientation turns the page and Size changes the paper, one undo step each', async ({
    page,
}) => {
    await start(page, 'text');
    const a4 = { width: 794, height: 1123 };
    expect(await pageSize(page)).toEqual(a4);

    await openTab(page, 'Layout');
    const orientation = page.getByRole('button', { name: 'Orientation' });
    await orientation.click();
    await expect(page.getByRole('menuitemradio', { name: 'Portrait' })).toBeChecked();
    await page.getByRole('menuitemradio', { name: 'Landscape' }).click();
    await expect.poll(() => pageSize(page)).toEqual({ width: a4.height, height: a4.width });

    /* The paper is told whichever way it lies, and changing it keeps the
       page lying. */
    await page.getByRole('button', { name: 'Size', exact: true }).click();
    await expect(page.getByRole('menuitemradio', { name: /^A4/ })).toBeChecked();
    await page.getByRole('menuitemradio', { name: /^Letter/ }).click();
    await expect.poll(() => pageSize(page)).toEqual({ width: 1056, height: 816 });
    const xml = await savedDocument(page);
    expect(xml).toMatch(/<w:pgSz [^>]*w:orient="landscape"/);
    expect(xml).toMatch(/<w:pgSz [^>]*w:w="15840"/);
    expect(xml).toMatch(/<w:pgSz [^>]*w:h="12240"/);

    await undo(page);
    await expect.poll(() => pageSize(page)).toEqual({ width: a4.height, height: a4.width });
    await undo(page);
    await expect.poll(() => pageSize(page)).toEqual(a4);

    /* What is there already is chosen again: nothing to undo but the text. */
    await page.getByRole('button', { name: 'Size', exact: true }).click();
    await page.getByRole('menuitemradio', { name: /^A4/ }).click();
    await orientation.click();
    await page.getByRole('menuitemradio', { name: 'Portrait' }).click();
    await undo(page);
    expect(await documentText(page)).toBe('');
});

test('the indent boxes set one side each, in inches, for every selected paragraph', async ({
    page,
}) => {
    await start(page, 'first');
    await page.keyboard.press('Enter');
    await page.keyboard.type('second');
    await openTab(page, 'Layout');
    const left = page.getByRole('spinbutton', { name: 'Indent left (in)' });
    const right = page.getByRole('spinbutton', { name: 'Indent right (in)' });
    await expect(left).toHaveValue('0');

    /* The second paragraph alone; Enter gives the focus back. */
    await left.fill('0.5');
    await left.press('Enter');
    await expect(input(page)).toBeFocused();
    await settle(page);
    await expect(left).toHaveValue('0.5');

    /* Both: they differ on the left, and only the right side is set. */
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    await expect(left).toHaveValue('');
    await right.fill('1');
    await right.press('Enter');
    await settle(page);
    const indents = [...(await savedDocument(page)).matchAll(/<w:ind [^>]*>/g)].map((m) => m[0]);
    expect(indents).toHaveLength(2);
    const side = (tag: string, names: string) =>
        new RegExp(`w:(?:${names})="(-?\\d+)"`).exec(tag)?.[1] ?? '0';
    expect(indents.map((tag) => side(tag, 'left|start'))).toEqual(['0', '720']);
    expect(indents.map((tag) => side(tag, 'right|end'))).toEqual(['1440', '1440']);

    await undo(page);
    await expect(right).toHaveValue('0');
});

test('Grow Font and Shrink Font step through the sizes of the list', async ({ page }) => {
    await start(page, 'word');
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    const size = page.getByLabel('Font size (pt)');
    const before = Number(await size.inputValue());
    const grow = page.getByRole('button', { name: 'Grow font' });
    await grow.click();
    await settle(page);
    const grown = Number(await size.inputValue());
    expect(grown).toBeGreaterThan(before);
    await grow.click();
    await page.getByRole('button', { name: 'Shrink font' }).click();
    await settle(page);
    expect(Number(await size.inputValue())).toBe(grown);
    await expect(input(page)).toBeFocused();
});

test('an emoji goes in where the caret is, and Backspace takes it whole', async ({ page }) => {
    await start(page, 'ab');
    await page.keyboard.press('ArrowLeft');
    await (await ribbonTool(page, 'Insert', 'Insert emoji')).click();
    const picker = page.getByRole('dialog', { name: 'Insert emoji' });
    const search = picker.getByRole('searchbox');
    await expect(search).toBeFocused();
    await search.fill('thumbs up');
    await picker.getByRole('button', { name: 'Thumbs up', exact: true }).click();
    await search.fill('red heart');
    await search.press('Enter');
    await expect(picker.getByRole('status')).toHaveText(/^Red heart inserted/);
    await page.keyboard.press('Escape');
    await expect(picker).toBeHidden();
    await input(page).focus();
    await settle(page);
    await page.keyboard.press('Backspace');
    expect(await documentText(page)).toBe('a\u{1F44D}b');
});

test('Cut, Copy and Paste work as buttons, with and without the look of the text', async ({
    page,
    context,
}) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await start(page);
    await page.keyboard.press('ControlOrMeta+b');
    await page.keyboard.type('bold');
    await page.keyboard.press('ControlOrMeta+Shift+ArrowLeft');
    await settle(page);

    const choose = async (name: RegExp) => {
        await page.getByRole('button', { name: 'Clipboard options' }).click();
        await page.getByRole('menuitem', { name }).click();
        await settle(page);
    };
    await choose(/^Copy/);
    await page.keyboard.press('End');
    await page.getByRole('button', { name: 'Paste', exact: true }).click();
    await expect.poll(() => page.locator('.a11y-mirror p').innerText()).toBe('boldbold');

    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    await choose(/^Cut/);
    await expect.poll(() => page.locator('.a11y-mirror p').innerText()).not.toContain('bold');
    /* Regular text here: "Keep text only" takes the words alone. */
    await page.keyboard.press('ControlOrMeta+Space');
    await page.keyboard.type('x');
    await settle(page);
    await choose(/^Keep text only/);
    await expect.poll(() => page.locator('.a11y-mirror p').innerText()).toBe('xboldbold');
    expect(await savedDocument(page)).not.toMatch(/<w:b\/>[^]*boldbold/);
});

test('the Picture tab comes with a selected picture and sets its size in inches', async ({
    page,
}) => {
    await start(page);
    /* 160 x 100 px at 96 dpi. */
    await insertPng(page, GREEN);
    const [picture] = await waitForImages(page, 1);
    const tab = page.locator('.nge-ribbon').getByRole('tab', { name: 'Picture', exact: true });
    await clickRect(page, picture!.rect);
    await expect(tab).toBeVisible();
    await expect(tab).toHaveAttribute('aria-selected', 'false');
    await openTab(page, 'Picture');
    const height = page.getByRole('spinbutton', { name: 'Height (inches)' });
    const width = page.getByRole('spinbutton', { name: 'Width (inches)' });
    await expect(width).toHaveValue('1.67');
    await expect(height).toHaveValue('1.04');

    /* The other side follows, as in Word. */
    await width.fill('3.2');
    await width.press('Enter');
    await settle(page);
    const [grown] = await images(page);
    expect(grown!.width_emu / 914_400).toBeCloseTo(3.2, 2);
    expect(grown!.width_emu / grown!.height_emu).toBeCloseTo(1.6, 2);

    /* The caret somewhere else: no picture, no tab. */
    await input(page).focus();
    await page.keyboard.press('Escape');
    await page.keyboard.press('ArrowRight');
    await settle(page);
    await expect(tab).toHaveCount(0);
});

/** Where the page stands in the room it has: 0 = in the middle. */
const offCentre = (page: Page): Promise<number> =>
    page.evaluate(() => {
        const at = (s: string) => document.querySelector(s)!.getBoundingClientRect();
        const room = at('.nge-shell__canvas');
        const sheet = at('.editor-page');
        return Math.round((sheet.left + sheet.right - room.left - room.right) / 2);
    });

test('the review column is closed until there is something in it, and remembers the user', async ({
    page,
}) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await start(page, 'some words here');
    const column = page.getByRole('complementary', { name: 'Review' });
    const caret = () =>
        page.evaluate(() => {
            const sheet = document.querySelector('.editor-page')!.getBoundingClientRect();
            const bar = document.querySelector('.caret')!.getBoundingClientRect();
            return [Math.round(bar.left - sheet.left), Math.round(bar.top - sheet.top)];
        });
    await expect(column).toBeHidden();
    expect(Math.abs(await offCentre(page))).toBeLessThanOrEqual(8);
    const place = await caret();

    /* The user's button; the caret and the focus stay, the page is centred in
       what is left. */
    await openTab(page, 'Review');
    const show = page.getByRole('button', { name: 'Show Comments' });
    await show.click();
    await expect(column).toBeVisible();
    await expect(show).toHaveAttribute('aria-pressed', 'true');
    await expect(input(page)).toBeFocused();
    expect(Math.abs(await offCentre(page))).toBeLessThanOrEqual(8);
    expect(await caret()).toEqual(place);
    await show.click();
    await expect(column).toBeHidden();

    /* Nobody asked in a new session: the first recorded change opens it. */
    await page.evaluate(() => sessionStorage.removeItem('nge.review-pane'));
    await start(page, 'text');
    await expect(column).toBeHidden();
    await (await ribbonTool(page, 'Review', 'Track changes')).click();
    await input(page).focus();
    await page.keyboard.type(' new');
    await expect(column).toBeVisible();

    /* Closed by the user: further changes do not bring it back. */
    await column.getByRole('button', { name: 'Close the review column' }).click();
    await expect(column).toBeHidden();
    await expect(input(page)).toBeFocused();
    await page.keyboard.press('Enter');
    await page.keyboard.type('another paragraph');
    await settle(page);
    await expect(column).toBeHidden();
    expect(await page.evaluate(() => sessionStorage.getItem('nge.review-pane'))).toBe('closed');
});

test('dark controls around a white page, kept for the next visit', async ({ page }) => {
    await start(page, 'text');
    const look = () =>
        page.evaluate(() => {
            const light = (s: string) => {
                const colour = getComputedStyle(document.querySelector(s)!).backgroundColor;
                return Math.max(...colour.match(/\d+/g)!.slice(0, 3).map(Number));
            };
            return {
                dark: light('.nge-shell__topbar') < 80 && light('.nge-shell__statusbar') < 80,
                page: light('.editor-page'),
            };
        });
    const choose = async (name: string) => {
        await (await ribbonTool(page, 'View', 'Dark Mode')).click();
        await page.getByRole('menuitemradio', { name }).click();
    };
    expect(await look()).toEqual({ dark: false, page: 255 });
    await choose('Dark');
    expect(await look()).toEqual({ dark: true, page: 255 });

    await boot(page);
    expect(await look()).toEqual({ dark: true, page: 255 });

    /* As the system is, and it follows while the editor is open. */
    await choose('Same as system');
    await page.emulateMedia({ colorScheme: 'light' });
    await expect.poll(look).toEqual({ dark: false, page: 255 });
    await page.emulateMedia({ colorScheme: 'dark' });
    await expect.poll(look).toEqual({ dark: true, page: 255 });
    await choose('Light');
    expect(await look()).toEqual({ dark: false, page: 255 });
});

test('the status bar is for a writer: page, words, language, one zoom', async ({ page }) => {
    await start(page, 'three short words');
    const bar = page.locator('.nge-statusbar');
    await expect(bar).toContainText('3 words');
    await expect(bar).toContainText('Page 1 of 1');
    await expect(bar).not.toContainText(/canvas|vello|sec(tion)? 1/i);
    await expect(bar.getByRole('combobox', { name: 'Language' })).toBeVisible();
    await expect(page.locator('.nge-zoom')).toHaveCount(1);

    /* The ruler goes, and is gone at the next visit too. */
    const ruler = page.locator('.nge-shell__ruler');
    await expect(ruler).toBeVisible();
    await openTab(page, 'View');
    await page.getByRole('button', { name: 'Ruler' }).click();
    await expect(ruler).toHaveCount(0);
    await boot(page);
    await expect(ruler).toHaveCount(0);
    await openTab(page, 'View');
    await page.getByRole('button', { name: 'Ruler' }).click();
    await expect(ruler).toBeVisible();
});
