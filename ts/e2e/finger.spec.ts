/* Issue #1137 - the document under a finger. Scrolling it moved the caret to
 * where the finger came down, and because the browser never says that such a
 * press ends, the mouse went on selecting without a button: the next letter
 * replaced everything in between.
 *
 * As in Word for the web: a finger scrolls, a tap places the caret, a second
 * one takes the word, a finger that is held takes the word and opens the
 * menu. */
import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, scrollViewportTo, settle, viewportScroll } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { fingerOf } from './helpers/finger';
import { clientPoint, images, insertPng, RED, waitForImages } from './helpers/images';
import { wrapText } from './helpers/picture-tools';
import { block, caretRectAt, client, inCell, openDocx, p, tbl } from './helpers/tables';

test.use({ hasTouch: true, viewport: { width: 1280, height: 900 } });

const CONTROLS = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/content_controls.docx', import.meta.url),
    ),
);
const LINES = Array.from({ length: 60 }, (_, i) => `Line ${i + 1} of the page`);
const ARABIC = 'كلمات في سطر';

/** The document: a line, a line in Arabic, a table, many lines. */
async function open(page: Page): Promise<void> {
    await boot(page);
    const body =
        p('First words here') +
        p(ARABIC, '<w:bidi/>') +
        tbl([4000, 4000], [[p('left cell'), p('right cell')]]) +
        LINES.map((line) => p(line)).join('');
    await openDocx(page, 'finger.docx', storedDocx(documentXml(body)));
    await settle(page);
}

/** At the caret's place `at` (in bytes) of a block. Finding it moves the caret. */
async function spot(page: Page, steps: Parameters<typeof caretRectAt>[1], at: number, dx = 0) {
    const r = await caretRectAt(page, steps, at);
    const c = await client(page, r.x, r.y + r.h / 2);
    return { x: c.x + dx, y: c.y };
}

/** What Ctrl+C takes along. */
const selected = (page: Page) =>
    page.evaluate(async () => {
        const e = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return e.plain as string;
    });

const caretAt = (page: Page) =>
    page.locator('.caret').evaluate((el) => {
        const { left, top } = (el as HTMLElement).style;
        return `${left} ${top}`;
    });

test('scrolling moves no caret, and the mouse selects nothing afterwards', async ({ page }) => {
    await open(page);
    const finger = await fingerOf(page);
    const down = await spot(page, block(12), 3);
    const words = await spot(page, block(0), 5);
    await finger.tap(words);
    const before = await caretAt(page);

    await finger.drag(down, { x: down.x, y: down.y - 200 });
    expect((await viewportScroll(page)).scrollTop, 'the page has moved').toBeGreaterThan(100);
    expect(await caretAt(page)).toBe(before);

    await page.mouse.move(words.x + 40, words.y + 80);
    await page.mouse.move(words.x + 90, words.y + 160, { steps: 4 });
    await settle(page);
    await expect(page.locator('.selection-rect')).toHaveCount(0);
    expect(await caretAt(page)).toBe(before);
    await page.keyboard.type('!');
    expect(await documentText(page)).toContain('First! words here');
    expect(await documentText(page)).toContain(LINES[11]!);
});

test('a tap places the caret and gives it the keys, on every page and in Arabic', async ({
    page,
}) => {
    await open(page);
    const finger = await fingerOf(page);
    /* The keys were elsewhere. */
    await page.getByRole('spinbutton', { name: 'Font size (pt)' }).focus();
    await finger.tap(await spot(page, block(0), 5));
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    await page.keyboard.type('1');
    /* Behind the first word, which ends on its left. In Arabic the bar ends at
     * its place (#1233). */
    const [word] = ARABIC.split(' ');
    await finger.tap(await spot(page, block(1), Buffer.byteLength(word!), 2));
    await page.keyboard.type('2');

    await scrollViewportTo(page, 1200);
    const second = page.locator('.editor-page[data-page-index="1"] canvas');
    await second.scrollIntoViewIfNeeded();
    await settle(page);
    const box = (await second.boundingBox())!;
    await finger.tap({ x: box.x + box.width / 2, y: box.y + box.height * 0.3 });
    await page.keyboard.type('3');

    const lines = (await documentText(page)).split('\n');
    expect(lines).toContain('First1 words here');
    expect(lines).toContain('كلمات2 في سطر');
    expect(lines.filter((l) => /^Line \d+ of the page3$/.test(l))).toHaveLength(1);
});

test('a second tap takes the word, a third the paragraph', async ({ page }) => {
    await open(page);
    const finger = await fingerOf(page);
    const at = await spot(page, block(0), 8);
    await finger.tap(at, 2);
    expect(await selected(page)).toBe('words ');
    await page.waitForTimeout(700);
    await finger.tap(at, 3);
    expect(await selected(page)).toBe('First words here');
});

test('a finger that is held takes the word and opens the menu there', async ({ page }) => {
    await open(page);
    const finger = await fingerOf(page);
    const menu = page.getByRole('menu', { name: 'Page menu' });

    await finger.tap(await spot(page, block(5), 2));
    const line = await finger.hold(await spot(page, block(0), 8));
    expect(await selected(page)).toBe('words ');
    await expect(menu.getByRole('menuitem', { name: /^Copy/ })).toBeEnabled();
    await line.lift();
    await expect(menu, 'the keys stay with it').toBeFocused();
    expect(await selected(page), 'the release is no tap').toBe('words ');

    const cell = await spot(page, inCell(block(2), 0, 1), 8);
    const held = await finger.hold(cell);
    await expect(menu).toBeVisible();
    await held.lift();
    await expect(menu).toBeVisible();
    expect(await selected(page)).toBe('cell');
    expect(Math.abs((await menu.boundingBox())!.x - cell.x), 'where the finger is').toBeLessThan(2);

    /* A tap beside it closes it and goes where it lands. */
    await finger.tap(await spot(page, block(0), 5));
    await expect(menu).toHaveCount(0);
    await page.keyboard.type('!');
    expect(await documentText(page)).toContain('First! words here');
});

test('a tap ticks a check box, a finger that is held does not', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'controls.docx', CONTROLS);
    const finger = await fingerOf(page);
    const box = await spot(page, block(1), 7, 4);
    await finger.tap(await spot(page, block(16), 2));
    const line = page.locator('.a11y-mirror p').nth(1);
    await finger.tap(box);
    await expect(line).toHaveText('Agree: ☒ yes');
    await (await finger.hold(box)).lift();
    await settle(page);
    await expect(line).toHaveText('Agree: ☒ yes');
});

test('a picture: a scroll leaves it alone, a tap selects it, a finger moves it', async ({
    page,
}) => {
    await open(page);
    const finger = await fingerOf(page);
    await finger.tap(await spot(page, block(8), 2));
    await insertPng(page, RED);
    await waitForImages(page, 1);
    await wrapText(page, 'In front of text');
    const handles = page.locator('.image-handles');
    const picture = async () => {
        const { rect } = (await images(page))[0]!;
        return { rect, at: await clientPoint(page, rect.x + rect.w / 2, rect.y + rect.h / 2) };
    };
    await finger.tap(await spot(page, block(0), 2));
    await expect(handles).toHaveCount(0);

    const first = await picture();
    await finger.drag(first.at, { x: first.at.x, y: first.at.y - 120 });
    expect((await viewportScroll(page)).scrollTop).toBeGreaterThan(50);
    await expect(handles).toHaveCount(0);

    const { rect, at } = await picture();
    await finger.tap(at);
    await expect(handles).toHaveCount(1);
    const { scrollTop } = await viewportScroll(page);
    await finger.drag(at, { x: at.x + 60, y: at.y + 40 });
    const dpr = await page.evaluate(() => window.devicePixelRatio);
    await expect
        .poll(async () => Math.round(((await picture()).rect.x - rect.x) / dpr))
        .toBe(60);
    expect((await viewportScroll(page)).scrollTop, 'the page stays').toBe(scrollTop);
    await expect(handles).toHaveCount(1);
});

test('the mouse still marks text, and stops where its button went up unseen', async ({ page }) => {
    await open(page);
    const [from, to] = [await spot(page, block(0), 6), await spot(page, block(0), 11)];
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 4 });
    await settle(page);
    expect(await selected(page)).toBe('words');
    /* A box of the system took the release: the next move has no button. */
    await page.evaluate(({ x, y }) => {
        const canvas = document.elementFromPoint(x, y)!;
        const move = { pointerId: 1, pointerType: 'mouse', bubbles: true, buttons: 0 };
        canvas.dispatchEvent(new PointerEvent('pointermove', { ...move, clientX: x, clientY: y }));
        canvas.dispatchEvent(
            new PointerEvent('pointermove', { ...move, clientX: x + 80, clientY: y + 60 }),
        );
    }, to);
    await settle(page);
    expect(await selected(page)).toBe('words');
    await page.mouse.up();
});
