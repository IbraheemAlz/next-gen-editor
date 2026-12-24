import { expect, test, type Locator, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { drawnBox } from './helpers/check-box';
import { boot, burst, documentText, openTab, setClock, settle } from './helpers/editor';
import { partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #862 - content controls behave like Word's: a click or Space ticks a
 * check box, a list opens from the button at the frame's end, a date from its
 * calendar, a placeholder goes with the first character typed and comes back
 * when the control is emptied, locks refuse with a reason.
 *
 * Every step under test is a real click on the page canvas, a real key press
 * or a click on the real popup; `__dispatch` only measures where a character
 * is. The text is read from the accessibility mirror, which moves no caret. */

const FIXTURE = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/content_controls.docx', import.meta.url),
    ),
);

/* The whole fixture is in view, however high the toolbar is: a place measured
 * before the caret goes to another line is still there for the click. */
test.use({ viewport: { width: 1280, height: 1400 } });

/** Paragraphs of the fixture (`test_fixtures_controls.rs`). */
const LINE = { check: 1, list: 3, combo: 4, date: 5, hijri: 6, name: 7, fixed: 8, locked: 9, notes: 13, end: 16 };

async function open(page: Page): Promise<void> {
    await boot(page);
    await openDocx(page, 'controls.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Every kind');
    await clickOn(page, LINE.end, 2);
}

const line = (page: Page, idx: number): Locator => page.locator('.a11y-mirror p').nth(idx);

/** Where the character `at` of paragraph `idx` is, in client px. In a
 *  placeholder there is no such place: it is the placeholder's end. */
async function spot(page: Page, idx: number, at: number): Promise<{ x: number; y: number }> {
    const from = await caretRectAt(page, block(idx), at);
    const c = await client(page, from.x, from.y + from.h / 2);
    return c;
}

/** A real click a little behind the character boundary `at` of a line. */
async function clickOn(page: Page, idx: number, at: number, dx = 4): Promise<void> {
    const p = await spot(page, idx, at);
    /* The measuring moved the caret: it must not be in the way of the click. */
    await caretRectAt(page, block(LINE.end), 0);
    await page.mouse.click(p.x + dx, p.y);
    await settle(page);
}

/** After this a click has ticked the box, or it never will: the shell sends the
 *  tick when it has the answer to the press. */
async function ticked(page: Page): Promise<void> {
    await settle(page);
    await settle(page);
}

const title = (page: Page): Locator => page.locator('.nge-content-control__title');
const status = (page: Page): Locator => page.locator('.nge-content-controls__status').first();
const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');

test('a click ticks the check box, Space clears it, undo and the file follow', async ({ page }) => {
    await open(page);
    await expect(title(page)).toHaveCount(0);
    await clickOn(page, LINE.check, 7);
    await expect(line(page, LINE.check)).toHaveText('Agree: ☒ yes');
    await expect(title(page)).toHaveText('Agree');
    await expect(status(page)).toHaveText('Agree, check box, ticked. Space changes it.');
    /* No shipped face has the two characters: the page draws them. */
    expect(await drawnBox(page, LINE.check, 7)).toBe('crossed');
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/document.xml')).toContain('<w14:checked w14:val="1"/>');

    await clickOn(page, LINE.end, 2);
    await expect(title(page)).toHaveCount(0);
    /* By keyboard: the arrow stops on the box. */
    await clickOn(page, LINE.check, 0, 1);
    for (let i = 0; i < 8; i += 1) await page.keyboard.press('ArrowRight');
    await expect(status(page)).toHaveText('Agree, check box, ticked. Space changes it.');
    await page.keyboard.press('Space');
    await expect(line(page, LINE.check)).toHaveText('Agree: ☐ yes');
    expect(await drawnBox(page, LINE.check, 7)).toBe('empty');
    await page.keyboard.press('ControlOrMeta+z');
    await expect(line(page, LINE.check)).toHaveText('Agree: ☒ yes');
});

test('a double click ticks twice and a drag not at all', async ({ page }) => {
    await open(page);
    const at = await spot(page, LINE.check, 7);
    await clickOn(page, LINE.end, 2);
    await page.mouse.dblclick(at.x + 4, at.y);
    await ticked(page);
    await expect(status(page)).toHaveText('Agree, check box, not ticked. Space changes it.');
    await expect(line(page, LINE.check)).toHaveText('Agree: ☐ yes');
    await clickOn(page, LINE.end, 2);
    await page.mouse.move(at.x + 4, at.y);
    await page.mouse.down();
    await page.mouse.move(at.x + 40, at.y, { steps: 4 });
    await page.mouse.up();
    await ticked(page);
    await expect(line(page, LINE.check)).toHaveText('Agree: ☐ yes');
});

test('a list opens from its button and by Alt+Down, all by keyboard', async ({ page }) => {
    await open(page);
    await clickOn(page, LINE.list, 12);
    await expect(title(page)).toHaveText('Region');
    const button = page.getByRole('button', { name: 'Choose an item: Region' });
    await button.click();
    const items = page.getByRole('menuitemradio');
    await expect(items).toHaveText(['Choose an item.', 'North', 'South']);
    await expect(items.first()).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(line(page, LINE.list)).toHaveText('Region: North');
    await expect(items).toHaveCount(0);
    await expect(input(page)).toBeFocused();

    await page.keyboard.press('Alt+ArrowDown');
    await expect(items.nth(1)).toBeFocused();
    await expect(items.nth(1)).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await expect(line(page, LINE.list)).toHaveText('Region: South');

    /* What is typed is refused, and the reason is said. */
    await page.keyboard.type('x');
    await expect(page.locator('.nge-toast')).toContainText('choose a value from the list');
    await expect(line(page, LINE.list)).toHaveText('Region: South');
    /* The list goes with the caret. */
    await page.keyboard.press('Alt+ArrowDown');
    await expect(items).toHaveCount(3);
    await clickOn(page, LINE.end, 2);
    await expect(items).toHaveCount(0);
});

test('a date is chosen from the calendar of its control', async ({ page }) => {
    await setClock(page, [2026, 12, 24]);
    await open(page);
    await clickOn(page, LINE.date, 12);
    await page.keyboard.press('Alt+ArrowDown');
    const dialog = page.getByRole('dialog', { name: 'Choose a date: Due' });
    await expect(dialog.getByRole('button', { name: 'Thursday, December 24, 2026' })).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Enter');
    await expect(line(page, LINE.date)).toHaveText('Due: Friday, 25 December 2026');
    await expect(dialog).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    /* Escape changes nothing and gives the focus back. */
    await page.keyboard.press('Alt+ArrowDown');
    await expect(dialog).toBeVisible();
    await page.keyboard.press('PageDown');
    await expect(dialog).toContainText('January 2027');
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await settle(page);
    await expect(line(page, LINE.date)).toHaveText('Due: Friday, 25 December 2026');
});

test('a Hijri date in a right-to-left line', async ({ page }) => {
    await open(page);
    const stored = '15/07/1448';
    const text = (await line(page, LINE.hijri).textContent())!;
    /* Offsets are UTF-8 bytes. */
    const at = Buffer.byteLength(text.slice(0, text.indexOf(stored) + 4));
    await clickOn(page, LINE.hijri, at, -2);
    const button = page.locator('.nge-content-control__open');
    await expect(button).toBeVisible();
    /* The button is at the end of the text: on its left. */
    const [b, f] = await Promise.all([
        button.boundingBox(),
        page.locator('.nge-content-control__frame').boundingBox(),
    ]);
    expect(b!.x + b!.width).toBeLessThan(f!.x + 4);
    await button.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('رجب');
    /* Forward is to the left here. */
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('Enter');
    await expect(line(page, LINE.hijri)).toHaveText(text.replace(stored, '16/07/1448'));
});

test('a placeholder goes with the first character and comes back', async ({ page }) => {
    await open(page);
    /* Click and type in one task: the text goes over the placeholder the
       click selected, never into it. */
    const end = await spot(page, LINE.name, 12);
    const at = { x: end.x - 30, y: end.y };
    await caretRectAt(page, block(LINE.end), 0);
    const page0 = (await page.locator('.editor-page[data-page-index="0"] canvas').boundingBox())!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    await burst(page, [
        { pointerdown: { x: (at.x - page0.x) * dpr, y: (at.y - page0.y) * dpr } },
        { pointerup: true },
        'A',
        'n',
        'n',
    ]);
    await expect(line(page, LINE.name)).toHaveText('Name: Ann (required)');
    await input(page).focus();
    for (let i = 0; i < 3; i += 1) await page.keyboard.press('Backspace');
    await expect(line(page, LINE.name)).toHaveText('Name: Enter your full name (required)');
    await page.keyboard.type('Bo');
    await expect(line(page, LINE.name)).toHaveText('Name: Bo (required)');
});

test('locks refuse with a reason', async ({ page }) => {
    await open(page);
    await clickOn(page, LINE.locked, 12);
    await expect(status(page)).toHaveText('Read, text, locked.');
    await openTab(page, 'Home');
    const bold = page.locator('.nge-tfmt__btn--bold');
    await expect(bold).toBeDisabled();
    await expect(bold).toHaveAttribute('title', 'Not available: the content of this control is locked');
    await page.keyboard.type('x');
    await expect(page.locator('.nge-toast')).toContainText('content of this control is locked');
    await expect(line(page, LINE.locked)).toHaveText('Read: Cannot be edited.');

    await clickOn(page, LINE.fixed, 0, 1);
    await page.keyboard.press('Shift+End');
    await page.keyboard.press('Delete');
    await expect(page.locator('.nge-toast')).toContainText('cannot be deleted');
    await expect(line(page, LINE.fixed)).toHaveText('Fixed: Cannot be deleted.');
});

test('one frame around paragraphs, none around a hidden control', async ({ page }) => {
    await open(page);
    await clickOn(page, LINE.notes, 3);
    const frame = page.locator('.nge-content-control__frame');
    await expect(frame).toHaveCount(1);
    await expect(title(page)).toHaveText('Notes');
    const [f, card] = await Promise.all([
        frame.boundingBox(),
        page.locator('.editor-page[data-page-index="0"]').boundingBox(),
    ]);
    /* From the text's start to the right margin (1 in each side), two lines. */
    expect(Math.abs(f!.x - (card!.x + 96))).toBeLessThan(5);
    expect(Math.abs(f!.x + f!.width - (card!.x + card!.width - 96))).toBeLessThan(5);
    expect(f!.height).toBeGreaterThan(30);
    await clickOn(page, 11, 9);
    await expect(frame).toHaveCount(0);
    await clickOn(page, 12, 8);
    await expect(frame).toHaveCSS('border-top-color', 'rgb(192, 0, 0)');
});
