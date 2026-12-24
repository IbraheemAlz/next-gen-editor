import { test, expect, type Page } from '@playwright/test';
import {
    boot,
    documentText,
    openTab,
    ribbonTool,
    rightToLeftHost,
    scrollViewportTo,
    settle,
    viewAtRest,
    viewportScroll,
    type RibbonTab,
} from './helpers/editor';
import { insertPng } from './helpers/images';

/* Issue #1065 - only the tabs of the ribbon: its button, Ctrl+F1 and a double
 * click fold the row of controls away and bring it back, the browser keeps the
 * choice, and meanwhile a tab brings its row over the page, which stays where
 * it is, until a command, a press or a key in the document, or Escape. */

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const tab = (page: Page, name: RibbonTab) =>
    page.locator('.nge-ribbon').getByRole('tab', { name, exact: true });
/** The rows in sight. */
const rows = (page: Page) => page.getByRole('tabpanel');
const row = (page: Page, name: RibbonTab) =>
    page.getByRole('tabpanel', { name, exact: true });
const box = async (page: Page) => (await page.locator('.editor-viewport').boundingBox())!;

/** A document of `text`, the caret behind it, and only the tabs. */
async function startFolded(page: Page, text = ''): Promise<void> {
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    if (text !== '') await page.keyboard.type(text);
    await page.keyboard.press('ControlOrMeta+F1');
    await expect(rows(page)).toHaveCount(0);
    await settle(page);
}

test('the button at the end of the row folds it away for the page, and the browser keeps that', async ({
    page,
}) => {
    await boot(page);
    const before = await box(page);
    await page.getByRole('button', { name: 'Show only the tabs' }).click();
    await expect(rows(page)).toHaveCount(0);
    const after = await box(page);
    expect(after.y).toBeLessThan(before.y - 40);
    expect(after.height).toBeGreaterThan(before.height + 40);
    /* The click took nothing from the document. */
    await expect(input(page)).toBeFocused();

    await boot(page);
    await expect(tab(page, 'Home')).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    /* In the row a tab brings, the same button keeps it. */
    await tab(page, 'Layout').click();
    await page.getByRole('button', { name: 'Keep the ribbon open' }).click();
    await page.keyboard.type('x');
    await settle(page);
    await expect(row(page, 'Layout')).toBeVisible();

    await boot(page);
    await expect(row(page, 'Home')).toBeVisible();
});

test('a tab brings its row over the page, which does not move', async ({ page }) => {
    await startFolded(page, 'one');
    await scrollViewportTo(page, 60);
    const still = { box: await box(page), scroll: await viewportScroll(page) };

    await tab(page, 'Insert').click();
    await expect(row(page, 'Insert')).toBeVisible();
    await expect(tab(page, 'Insert')).toHaveAttribute('aria-selected', 'true');
    await viewAtRest(page);
    expect({ box: await box(page), scroll: await viewportScroll(page) }).toEqual(still);
    const over = (await row(page, 'Insert').boundingBox())!;
    expect(over.y + over.height, 'it lies on the page').toBeGreaterThan(still.box.y);
    /* Over everything there: what a click would hit is the control. */
    for (const button of await row(page, 'Insert').getByRole('button').all()) {
        if (await button.isEnabled()) await button.click({ trial: true });
    }
    await expect(input(page)).toBeFocused();

    /* Another tab, another row; the same again: away with it. */
    await tab(page, 'Home').click();
    await expect(row(page, 'Home')).toBeVisible();
    await tab(page, 'Home').click();
    await expect(rows(page)).toHaveCount(0);
});

test('the row goes with a command, a press in the document and the next key there', async ({
    page,
}) => {
    await startFolded(page, 'one');
    await tab(page, 'Insert').click();
    await row(page, 'Insert').getByRole('button', { name: 'Page Break' }).click();
    await expect(rows(page)).toHaveCount(0);
    await expect(page.locator('.editor-page')).toHaveCount(2);

    /* A switch leaves it there for the next one, as in a box of the ribbon. */
    await tab(page, 'Home').click();
    const bold = row(page, 'Home').getByRole('button', { name: 'Bold', exact: true });
    await bold.click();
    await expect(bold).toHaveAttribute('aria-pressed', 'true');
    await expect(row(page, 'Home')).toBeVisible();
    await page.keyboard.type('two');
    await expect(rows(page)).toHaveCount(0);

    await tab(page, 'Review').click();
    await expect(row(page, 'Review')).toBeVisible();
    const paper = await box(page);
    await page.mouse.click(paper.x + paper.width / 2, paper.y + paper.height / 2);
    await expect(rows(page)).toHaveCount(0);
    expect((await documentText(page)).replace(/\s+/g, ' ')).toBe('one two');
});

test('a number typed in the row reaches the document, and Enter ends the row', async ({ page }) => {
    await startFolded(page, 'one');
    await tab(page, 'Layout').click();
    const left = row(page, 'Layout').getByRole('spinbutton', { name: 'Indent left (in)' });
    await left.fill('1');
    await expect(row(page, 'Layout')).toBeVisible();
    await left.press('Enter');
    await expect(rows(page)).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await tab(page, 'Layout').click();
    await expect(left).toHaveValue('1');
});

test('a double click on a tab folds the ribbon and opens it for good', async ({ page }) => {
    await boot(page);
    await tab(page, 'Layout').dblclick();
    await expect(rows(page)).toHaveCount(0);
    await tab(page, 'Insert').dblclick();
    await expect(row(page, 'Insert')).toBeVisible();
    await page.keyboard.type('x');
    await settle(page);
    await expect(row(page, 'Insert')).toBeVisible();
});

test('with the keys alone', async ({ page }) => {
    await startFolded(page, 'one');
    /* To the tabs and along them: nothing opens by itself. */
    await page.keyboard.press('ControlOrMeta+F6');
    await expect(tab(page, 'Home')).toBeFocused();
    await expect(tab(page, 'Home')).toHaveAttribute('aria-expanded', 'false');
    await page.keyboard.press('ArrowRight');
    await expect(tab(page, 'Insert')).toBeFocused();
    await expect(rows(page)).toHaveCount(0);

    await page.keyboard.press('Enter');
    await expect(row(page, 'Insert')).toBeVisible();
    await expect(tab(page, 'Insert')).toHaveAttribute('aria-expanded', 'true');
    await page.keyboard.press('ArrowRight');
    await expect(row(page, 'Layout')).toBeVisible();

    /* Tab goes on into the row, past the buttons at the end of the strip. */
    const inRow = () =>
        page.evaluate(() => document.activeElement?.closest('[role="tabpanel"]') != null);
    for (let presses = 0; !(await inRow()); presses++) {
        expect(presses, 'the row is a few stops away').toBeLessThan(5);
        await page.keyboard.press('Tab');
        await expect(row(page, 'Layout')).toBeVisible();
    }
    /* Escape: back to the tab, then to the document. */
    await page.keyboard.press('Escape');
    await expect(rows(page)).toHaveCount(0);
    await expect(tab(page, 'Layout')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(input(page)).toBeFocused();
    await page.keyboard.type(' two');

    await page.keyboard.press('ControlOrMeta+F6');
    await page.keyboard.press('ArrowDown');
    await expect(row(page, 'Layout')).toBeVisible();
    await page.keyboard.press('ControlOrMeta+F6');
    await expect(input(page)).toBeFocused();
    await expect(rows(page)).toHaveCount(0);
    await page.keyboard.type(' three');
    expect(await documentText(page)).toBe('one two three');

    await page.keyboard.press('ControlOrMeta+F1');
    await expect(row(page, 'Layout')).toBeVisible();
});

test('Escape closes what is open in the row, then the row, and only then means the document', async ({
    page,
}) => {
    await startFolded(page);
    await (await ribbonTool(page, 'Insert', 'Edit header')).click();
    const inHeader = tab(page, 'Header & Footer');
    await expect(inHeader).toBeVisible();
    await expect(rows(page), 'the tab that came did not open').toHaveCount(0);

    await (await ribbonTool(page, 'Home', 'Text colour')).click();
    const colours = page.getByRole('dialog', { name: 'Text colour' });
    await expect(colours).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(colours).toHaveCount(0);
    await expect(row(page, 'Home')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(rows(page)).toHaveCount(0);
    await settle(page);
    await expect(inHeader).toBeVisible();

    /* What was open in the row goes with it: it does not come back, and it
     * does not take the Escape meant for the header. */
    await (await ribbonTool(page, 'Home', 'Text colour')).click();
    await expect(colours).toBeVisible();
    await page.keyboard.type('x');
    await expect(rows(page)).toHaveCount(0);
    await tab(page, 'Home').click();
    await expect(row(page, 'Home')).toBeVisible();
    await expect(colours).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(rows(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(inHeader).toHaveCount(0);
});

test('the tools of a selected picture: the row goes, the picture stays selected', async ({
    page,
}) => {
    await startFolded(page, 'one');
    await insertPng(page, 'teal');
    /* Its tab is there for as long as it is selected. */
    const picture = tab(page, 'Picture');
    await expect(picture).toBeVisible();
    await expect(rows(page), 'the tab that came did not open').toHaveCount(0);

    await picture.click();
    await row(page, 'Picture').getByRole('button', { name: 'Wrap Text' }).click();
    await page.getByRole('menuitemradio', { name: 'Square', exact: true }).click();
    await expect(rows(page)).toHaveCount(0);
    await settle(page);

    await picture.click();
    const height = row(page, 'Picture').getByRole('spinbutton', { name: 'Height (inches)' });
    await height.fill('1');
    await height.press('Enter');
    await expect(rows(page)).toHaveCount(0);
    await settle(page);

    await picture.click();
    await expect(height).toHaveValue('1');
    await page.keyboard.press('Escape');
    await expect(rows(page)).toHaveCount(0);
    await expect(picture, 'Escape was for the row').toBeVisible();
    await page.keyboard.press('Escape');
    await expect(picture, 'and this one for the picture').toHaveCount(0);
});

test('a dialog opened from the row hands the focus to the document when it closes', async ({
    page,
}) => {
    await startFolded(page, 'one');
    await openTab(page, 'Layout');
    const setup = await ribbonTool(page, 'Layout', 'Page setup');
    await setup.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog', { name: /page setup/i });
    await expect(dialog).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await page.keyboard.type(' two');
    expect(await documentText(page)).toBe('one two');
});

test('on a phone and in a right-to-left host', async ({ page }) => {
    await rightToLeftHost(page);
    await page.setViewportSize({ width: 360, height: 740 });
    await startFolded(page);
    await expect(page.locator('html')).toHaveAttribute('dir', 'rtl');
    await openTab(page, 'Home');
    const over = (await row(page, 'Home').boundingBox())!;
    expect(over.x).toBeGreaterThanOrEqual(0);
    expect(over.x + over.width).toBeLessThanOrEqual(360);
    /* A group that became a button opens its box from there too. */
    const bold = await ribbonTool(page, 'Home', 'Bold');
    await bold.click();
    await expect(bold).toHaveAttribute('aria-pressed', 'true');

    /* The switch is in the line of File, at its end, whether the row shows. */
    const keep = page.getByRole('button', { name: 'Keep the ribbon open' });
    expect((await keep.boundingBox())!.x).toBeLessThan(30);
    await keep.click();
    await page.keyboard.type('x');
    await settle(page);
    await expect(row(page, 'Home')).toBeVisible();
    await page.getByRole('button', { name: 'Show only the tabs' }).click();
    await expect(rows(page)).toHaveCount(0);
    await keep.click();
    await expect(row(page, 'Home')).toBeVisible();
});
