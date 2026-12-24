import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { outline, savedXml } from './helpers/outline';
import { block, caretRectAt, client, openDocx, p } from './helpers/tables';

/* Issue #1195 - a paragraph picked with three clicks goes as a whole: Delete,
 * Backspace and Ctrl+X leave no empty line behind (Word for the web and Google
 * Docs, measured 2026-12-24). Real clicks and keys, the saved document. */

test.use({ viewport: { width: 1280, height: 1000 } });

const TEXT = ['one two', 'three four', 'five six'];

const lines = async (page: Page): Promise<string[]> => outline(await savedXml(page));

async function open(page: Page): Promise<void> {
    await boot(page);
    const body = TEXT.map((text) => p(text)).join('');
    await openDocx(page, 'paragraphs.docx', storedDocx(documentXml(body)));
    await settle(page);
}

/** A point in the paragraph `idx`, in device px of page 1. */
async function within(page: Page, idx: number): Promise<{ x: number; y: number }> {
    const caret = await caretRectAt(page, block(idx), 2);
    return { x: caret.x, y: caret.y + caret.h / 2 };
}

async function pick(page: Page, idx: number): Promise<void> {
    const at = await within(page, idx);
    const to = await client(page, at.x, at.y);
    await page.mouse.click(to.x, to.y, { clickCount: 3 });
    await settle(page);
}

for (const key of ['Delete', 'Backspace']) {
    test(`three clicks and ${key} leave no empty line`, async ({ page }) => {
        await open(page);
        await pick(page, 1);
        await press(page, key);
        expect(await lines(page)).toEqual(['one two', 'five six']);
        /* One step brings it back, selected: the same key takes it again. */
        await press(page, 'Control+z');
        expect(await lines(page)).toEqual(TEXT);
        await press(page, key);
        expect(await lines(page)).toEqual(['one two', 'five six']);
        /* The caret is where the paragraph was. */
        await page.keyboard.type('X');
        await settle(page);
        expect(await lines(page)).toEqual(['one two', 'Xfive six']);
        /* The last one leaves its line: something has to end the document. */
        await pick(page, 1);
        await press(page, key);
        expect(await lines(page)).toEqual(['one two', '']);
    });
}

test('what is typed over a picked paragraph has the line to itself', async ({ page }) => {
    await open(page);
    await pick(page, 1);
    await page.keyboard.type('new');
    await settle(page);
    expect(await lines(page)).toEqual(['one two', 'new', 'five six']);
    /* Its text alone, by the keyboard: the line stays (as in Google Docs). */
    await press(page, 'Home');
    await press(page, 'Shift+End');
    await press(page, 'Delete');
    expect(await lines(page)).toEqual(['one two', '', 'five six']);
});

test('the keys that follow three clicks at once do the same', async ({ page }) => {
    await open(page);
    const at = await within(page, 1);
    await burst(page, [
        { pointerdown: { ...at, clicks: 3 } },
        { pointerup: true },
        { key: 'Delete' },
        'X',
    ]);
    await settle(page);
    expect(await lines(page)).toEqual(['one two', 'Xfive six']);
});

test('a picked paragraph is moved by cutting and pasting it', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page);
    await pick(page, 1);
    await press(page, 'Control+x');
    await expect.poll(() => lines(page)).toEqual(['one two', 'five six']);
    await press(page, 'Control+Home');
    await press(page, 'Control+v');
    await expect.poll(() => lines(page)).toEqual(['three four', 'one two', 'five six']);
    /* Over another whole paragraph it takes its place. */
    await press(page, 'Control+z');
    await expect.poll(() => lines(page)).toEqual(['one two', 'five six']);
    await pick(page, 1);
    await press(page, 'Control+v');
    await expect.poll(() => lines(page)).toEqual(['one two', 'three four']);
});
