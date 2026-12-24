import { test, expect, type Page } from '@playwright/test';
import { answered, boot, burst, ribbonTool, settle } from './helpers/editor';
import { pickTableSize } from './helpers/tables';

/* Issue #131 — a footnote referred to from a table cell, with the mouse and the
 * keys alone: the caret in a cell, Insert footnote, the note's text, Escape,
 * and the text goes on in the cell behind the reference. The rules (pages,
 * numbering, review, saving): `cell_note_tests.rs`, `row_note_tests.rs`. */

async function tableAtCaret(page: Page): Promise<void> {
    await page.keyboard.press('Control+a');
    await page.keyboard.type('Before');
    await page.keyboard.press('Enter');
    await pickTableSize(page);
    await answered(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
}

test('a footnote goes into a table cell and the caret back to it', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await tableAtCaret(page);
    await page.keyboard.type('cell');
    const footnote = await ribbonTool(page, 'References', 'Insert footnote');
    await expect(footnote).toBeEnabled();
    await footnote.click();
    await expect(page.getByRole('button', { name: 'Close footnote editing' })).toBeVisible();
    await page.keyboard.type('the note');
    await page.keyboard.press('Escape');
    await page.keyboard.type(' goes on');
    await settle(page);

    const mirror = page.locator('.a11y-mirror');
    const note = mirror.locator('[role="doc-footnote"]');
    await expect(note).toHaveCount(1);
    await expect(note).toContainText('the note');
    const cell = mirror.locator('td, [role="cell"]').first();
    await expect(cell).toContainText('cell');
    await expect(cell).toContainText('goes on');
    await expect(cell.locator('[role="doc-noteref"]')).toHaveCount(1);
});

test('typing right behind the click on Footnote lands in the note', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await tableAtCaret(page);
    const footnote = await ribbonTool(page, 'References', 'Insert footnote');
    await expect(footnote).toBeEnabled();
    await burst(page, ['c', { click: 'button[aria-label="Insert footnote"]' }, 'n', 'o']);
    await settle(page);
    await page.keyboard.press('Escape');
    await page.keyboard.type('x');
    await settle(page);
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror.locator('[role="doc-footnote"]')).toContainText('no');
    const cell = mirror.locator('td, [role="cell"]').first();
    await expect(cell.locator('p').first()).toHaveText(/^c1?x$/);
});

/* Issue #216 — only the note is patched: the table of a screen reader's page
 * stays the element it was, so the reader keeps its place in it. */
test('typing in the note of a cell leaves the table of the mirror alone', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await tableAtCaret(page);
    await page.keyboard.type('cell');
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await page.keyboard.type('a');
    await settle(page);
    const mirror = page.locator('.a11y-mirror');
    const note = mirror.locator('[role="doc-footnote"]');
    await expect(note).toContainText('a');
    await mirror.locator('table').evaluate((t) => ((t as any).__same = true));
    await page.keyboard.type('bc');
    await expect(note).toContainText('abc');
    await expect(note).toHaveAttribute('aria-current', 'true');
    expect(await mirror.locator('table').evaluate((t) => (t as any).__same)).toBe(true);
    expect(await note.evaluate((n) => n.closest('td, [role="gridcell"]') !== null)).toBe(true);
});
