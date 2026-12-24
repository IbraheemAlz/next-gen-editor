import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { newDocument, openFile, saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { packageMarkers, shownMarkers } from './helpers/lists';
import { block, caretRectAt } from './helpers/tables';

/* Issue #1221 — the arrows beside the two list buttons: the bullet and the
 * number format of a list. Chosen with the mouse and with the keyboard, saved
 * and opened again; what Word will count in the saved file is read by
 * `packageMarkers`, which shares nothing with the engine. */

const INPUT = 'textarea[data-nge-hidden-input]';
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const markers = async (page: Page): Promise<Array<string | null>> => {
    await settle(page);
    return (await shownMarkers(page)).map((l) => l.marker);
};

/** Opens the menu of an arrow with the mouse. */
async function openMenu(page: Page, name: string): Promise<void> {
    await settle(page);
    await (await ribbonTool(page, 'Home', name)).click();
    await expect(page.getByRole('menu', { name })).toBeVisible();
}

/** Chooses a row of the menu with the mouse. */
async function choose(page: Page, menu: string, row: string): Promise<void> {
    await openMenu(page, menu);
    await page.getByRole('menuitemradio', { name: row, exact: true }).click();
    await settle(page);
}

const rows = (page: Page): Promise<string[]> =>
    page.locator('[role="menu"] .nge-list-format__numbers').allTextContents();

/** The row the open menu shows as chosen. */
const chosen = (page: Page) => page.locator('[role="menuitemradio"][aria-checked="true"]');

async function reopen(page: Page): Promise<Buffer> {
    const saved = await saveFile(page);
    await openFile(page, { name: 'lists.docx', mimeType: DOCX, buffer: saved });
    await page.locator(INPUT).focus();
    return saved;
}

const inPackage = (saved: Buffer): Array<string | null> =>
    packageMarkers(saved).map((l) => l.marker);

test.beforeEach(async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.locator(INPUT).focus();
});

test('a number format changes the whole list, with the mouse', async ({ page }) => {
    /* No list yet: the choice begins one, and typing goes on in it. */
    await choose(page, 'Numbering options', '(1)  (2)  (3)');
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type('one');
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    await page.keyboard.press('Enter');
    await page.keyboard.type('three');
    expect(await markers(page)).toEqual(['(1)', '(2)', '(3)']);

    await page.keyboard.press('ArrowUp');
    await choose(page, 'Numbering options', 'A.  B.  C.');
    expect(await markers(page)).toEqual(['A.', 'B.', 'C.']);
    const button = page.getByRole('button', { name: 'Numbered list', exact: true });
    await expect(button).toHaveAttribute('aria-pressed', 'true');
    await openMenu(page, 'Numbering options');
    await expect(chosen(page)).toHaveText('A.  B.  C.');
    await expect(chosen(page)).toBeFocused();
    await page.keyboard.press('Escape');

    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    expect(await markers(page)).toEqual(['(1)', '(2)', '(3)']);
    await page.keyboard.press('Control+y');
    expect(await markers(page)).toEqual(['A.', 'B.', 'C.']);

    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['A.', 'B.', 'C.']);
    expect(await markers(page)).toEqual(['A.', 'B.', 'C.']);
    /* Behind the last item the list goes on in its format. */
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('four');
    expect(await markers(page)).toEqual(['A.', 'B.', 'C.', 'D.']);
});

test('a bullet, with the keyboard, and any symbol as one', async ({ page }) => {
    await page.keyboard.type('one');
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    await page.keyboard.press('Control+a');
    const arrow = await ribbonTool(page, 'Home', 'Bullet options');
    await arrow.focus();
    await page.keyboard.press('ArrowDown');
    const row = (name: string) => page.getByRole('menuitemradio', { name, exact: true });
    await expect(row('Round bullet')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(row('Square bullet')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(arrow).toBeFocused();
    expect(await markers(page)).toEqual(['■', '■']);

    /* A bullet of a face the editor loads only when a document needs it. */
    const face = page.waitForResponse((r) => /Symbols2/.test(r.url()));
    await page.keyboard.press('ArrowDown');
    await expect(row('Square bullet')).toBeFocused();
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowUp');
    await expect(row('Check mark')).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await markers(page)).toEqual(['✓', '✓']);
    expect((await face).ok()).toBe(true);

    /* Any other: the box of Insert > Symbol. */
    await page.keyboard.press('ArrowDown');
    await expect(row('Check mark')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    const box = page.getByRole('dialog', { name: 'Bullet symbol' });
    await expect(box.getByRole('searchbox')).toBeFocused();
    await expect(box.getByRole('button', { name: 'Non-breaking space' })).toHaveCount(0);
    await page.keyboard.type('small black square');
    await page.keyboard.press('Enter');
    await expect(box).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    expect(await markers(page)).toEqual(['▪', '▪']);

    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['▪', '▪']);
    expect(await markers(page)).toEqual(['▪', '▪']);
});

test('Arabic text: its formats first, the number right of the text', async ({ page }) => {
    await openMenu(page, 'Numbering options');
    expect((await rows(page))[0]).toBe('1.  2.  3.');
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await page.keyboard.type('مقدمة');
    await page.keyboard.press('Enter');
    await page.keyboard.type('خاتمة');
    await page.keyboard.press('Control+a');
    await openMenu(page, 'Numbering options');
    expect((await rows(page)).slice(0, 5)).toEqual([
        '١.  ٢.  ٣.',
        'أ.  ب.  ت.',
        'أ -  ب -  ت -',
        'أ.  ب.  ج.',
        '1.  2.  3.',
    ]);
    await page.getByRole('menuitemradio', { name: '١.  ٢.  ٣.', exact: true }).click();
    expect(await markers(page)).toEqual(['١.', '٢.']);

    /* The text ends at its indent; between it and the margin is the number. */
    const text = await caretRectAt(page, block(0));
    const pt = (await page.evaluate(() => (window.devicePixelRatio || 1) * 96)) / 72;
    const right = (595.3 - 72) * pt;
    expect((right - text.x) / pt).toBeCloseTo(36, 0);
    const strip = async (from: number, to: number): Promise<number> => {
        const points = [];
        for (let x = from; x < to; x += 1) {
            for (let y = 0; y < text.h; y += 1) points.push({ x, y: text.y + y });
        }
        return (await pixels(page, points)).filter((p) => p && p[3] > 200 && p[1] < 110).length;
    };
    expect(await strip(text.x + 2, right)).toBeGreaterThan(5);
    expect(await strip(72 * pt, 100 * pt)).toBe(0);

    await choose(page, 'Numbering options', 'أ -  ب -  ت -');
    expect(await markers(page)).toEqual(['أ -', 'ب -']);
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['أ -', 'ب -']);
    expect(await markers(page)).toEqual(['أ -', 'ب -']);

    await choose(page, 'Numbering options', '١.  ٢.  ٣.');
    const digits = await reopen(page);
    expect(inPackage(digits)).toEqual(['١.', '٢.']);
    expect(await markers(page)).toEqual(['١.', '٢.']);
    expect(readZipEntry(digits, 'word/numbering.xml')).toContain('w:format="١, ٢, ٣, ..."');
});

test('the menus are there in a narrow window and in a table cell', async ({ page }) => {
    await page.setViewportSize({ width: 700, height: 800 });
    await openTab(page, 'Insert');
    await (await ribbonTool(page, 'Insert', 'Insert table')).click();
    await page.getByRole('menuitem', { name: '2 × 2 table', exact: true }).click();
    await page.locator(INPUT).focus();
    await page.keyboard.type('cell');
    await choose(page, 'Bullet options', 'Dash');
    expect((await markers(page)).filter((m) => m !== null)).toEqual(['–']);
});
