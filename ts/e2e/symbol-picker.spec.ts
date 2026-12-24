import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #851 - Insert > Symbol. Through the real toolbar and keyboard: a
 * symbol goes in where the caret is, as if typed, and the document DRAWS it
 * (the page's opaque ink, read back in the worker: headless Chrome does not
 * composite the page). In Arabic text that needs a second face (issue #790):
 * Amiri has no arrows. */

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const trigger = (page: Page) => page.getByRole('button', { name: 'Insert symbol' });
const picker = (page: Page) => page.getByRole('dialog', { name: 'Insert symbol' });
const search = (page: Page) => picker(page).getByRole('searchbox');
/** The symbol's button in its own group (not in the recently used row). */
const symbol = (page: Page, name: string) =>
    picker(page)
        .locator('[data-group]:not([data-group="recent"])')
        .getByRole('button', { name, exact: true });
const recentNames = (page: Page): Promise<(string | null)[]> =>
    picker(page)
        .getByRole('group', { name: 'Recently used' })
        .getByRole('button')
        .evaluateAll((all) => all.map((b) => b.getAttribute('aria-label')));

/** An empty document, the caret in it. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
}

async function ink(page: Page): Promise<number> {
    await settle(page);
    const all = await page.evaluate(() => (window as any).__engineClient.probePageInk());
    return all[0] ?? 0;
}

test('symbols go into Arabic text at the caret, are drawn, and the picker stays open', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.type('من  إلى');
    /* Between the two spaces. */
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowRight');
    const before = await ink(page);

    await trigger(page).click();
    await expect(search(page)).toBeFocused();
    /* The button is near the edge of the window; the box stays inside it. */
    const box = (await picker(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    await symbol(page, 'Rightwards arrow').click();
    const arrow = await ink(page);
    expect(arrow, 'the arrow is drawn, not a missing glyph').toBeGreaterThan(before + 20);
    await expect(picker(page)).toBeVisible();

    await symbol(page, 'Saudi riyal sign').click();
    const riyal = await ink(page);
    expect(riyal, 'the riyal sign is drawn').toBeGreaterThan(arrow + 20);

    /* A search, a click on the result, and the search box keeps the focus. */
    await search(page).fill('صلى الله');
    await picker(page).getByRole('button', { name: 'Sallallahu alayhi wa sallam', exact: true }).click();
    await expect(search(page)).toBeFocused();
    expect(await ink(page), 'the honorific is drawn').toBeGreaterThan(riyal + 20);

    /* Closing puts the user back where they were. */
    await page.keyboard.press('Escape');
    await expect(picker(page)).toBeHidden();
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('من \u2192\u20C1\uFDFA! إلى');
});

test('the keyboard alone: search, Enter, arrows, Escape', async ({ page }) => {
    await start(page);
    await page.keyboard.type('a');
    await trigger(page).focus();
    await page.keyboard.press('Enter');
    await expect(search(page)).toBeFocused();

    /* Enter takes the first match. */
    await page.keyboard.type('em dash');
    await page.keyboard.press('Enter');
    await search(page).fill('non-breaking space');
    await page.keyboard.press('Enter');
    await expect(picker(page).locator('[role="status"]')).toHaveText(/^Non-breaking space inserted/);

    /* Into the list and along it: the first group's second symbol. */
    await search(page).fill('');
    await page.keyboard.press('ArrowDown');
    await expect(symbol(page, 'Em dash')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(symbol(page, 'En dash')).toBeFocused();
    await page.keyboard.press('Enter');
    /* Up from the first row is the search box again. */
    await page.keyboard.press('ArrowUp');
    await expect(search(page)).toBeFocused();

    await page.keyboard.press('Escape');
    await page.keyboard.type('b');
    expect(await documentText(page)).toBe('a\u2014\u00A0\u2013b');

    /* The three are on top the next time, newest first. */
    await trigger(page).click();
    await expect
        .poll(() => recentNames(page))
        .toEqual(['En dash', 'Non-breaking space', 'Em dash']);
    await search(page).fill('zzz');
    await expect(picker(page)).toContainText('No symbol is called “zzz”.');
});

test('a symbol takes the formatting typed text would, and one Ctrl+Z takes it back', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.press('ControlOrMeta+b');
    await trigger(page).click();
    await symbol(page, 'Copyright sign').click();
    await page.keyboard.press('Escape');
    await page.keyboard.press('Shift+ArrowLeft');
    await expect(page.getByRole('button', { name: 'Bold' })).toHaveAttribute('aria-pressed', 'true');
    await page.keyboard.press('ControlOrMeta+z');
    expect(await documentText(page)).toBe('');
});
