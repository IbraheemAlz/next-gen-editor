import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { newDocument, openFile, saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { packageMarkers, shownMarkers } from './helpers/lists';
import { block, caretRectAt } from './helpers/tables';

/* Issues #1221 / #1223 — the arrows beside the two list buttons: the bullet,
 * the number format and the lists with several levels, as Word for the web has
 * them (measured 2026-12-24). Chosen with the mouse and with the keyboard,
 * saved and opened again; what Word will count in the saved file is read by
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

/** The cell `name` of one part of the open menu. */
const cell = (page: Page, part: string, name: string) =>
    page
        .getByRole('group', { name: part, exact: true })
        .getByRole('menuitemradio', { name, exact: true });

const LEVELS = 'Lists with several levels';

/** Chooses a cell of a menu's library with the mouse. */
async function choose(page: Page, menu: string, name: string): Promise<void> {
    await openMenu(page, menu);
    const library = menu === 'Bullet options' ? 'Bullet Library' : 'Numbering Library';
    await cell(page, library, name).click();
    await settle(page);
}

/** The names of a part's cells. The menu stands before the engine has said what
 *  the document has. */
const cells = (page: Page, part: string): Promise<Array<string | null>> =>
    page
        .getByRole('group', { name: part, exact: true })
        .getByRole('menuitemradio')
        .evaluateAll((all) => all.map((c) => c.getAttribute('aria-label')));

/** What the open menu shows as chosen, in every part. */
const chosen = (page: Page) => page.locator('[role="menuitemradio"][aria-checked="true"]');

/** Selects a word in the item at the caret's line. */
async function selectWord(page: Page): Promise<void> {
    await page.keyboard.press('Home');
    await page.keyboard.press('Control+Shift+ArrowRight');
}

async function typeLines(page: Page, lines: readonly string[]): Promise<void> {
    for (const [at, line] of lines.entries()) {
        if (at > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(line);
    }
}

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
    await openMenu(page, 'Numbering options');
    expect(await cells(page, 'Numbering Library')).toHaveLength(15);
    await expect(page.getByRole('group', { name: 'Document Number Formats' })).toHaveCount(0);
    await cell(page, 'Numbering Library', '(1) (2) (3)').click();
    await expect(page.locator(INPUT)).toBeFocused();
    await typeLines(page, ['one', 'two', 'three']);
    expect(await markers(page)).toEqual(['(1)', '(2)', '(3)']);

    /* The caret alone: the whole list. */
    await page.keyboard.press('ArrowUp');
    await choose(page, 'Numbering options', 'A. B. C.');
    expect(await markers(page)).toEqual(['A.', 'B.', 'C.']);
    const button = page.getByRole('button', { name: 'Numbered list', exact: true });
    await expect(button).toHaveAttribute('aria-pressed', 'true');
    await openMenu(page, 'Numbering options');
    await expect(cell(page, 'Numbering Library', 'A. B. C.')).toBeFocused();
    await expect(chosen(page)).toHaveCount(2);
    await expect.poll(() => cells(page, 'Document Number Formats')).toEqual(['A. B. C.']);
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

test('a selection takes its items out into a list of their own', async ({ page }) => {
    await choose(page, 'Numbering options', 'a) b) c)');
    await typeLines(page, ['one two', 'three four', 'five six', 'seven eight']);
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await selectWord(page);
    await choose(page, 'Numbering options', '(I) (II) (III)');
    expect(await markers(page)).toEqual(['a)', '(I)', 'b)', 'c)']);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    expect(await markers(page)).toEqual(['a)', 'b)', 'c)', 'd)']);

    /* Parts of two items. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Shift+ArrowDown');
    await choose(page, 'Numbering options', '(I) (II) (III)');
    expect(await markers(page)).toEqual(['a)', '(I)', '(II)', 'b)']);
    await openMenu(page, 'Numbering options');
    await expect
        .poll(() => cells(page, 'Document Number Formats'))
        .toEqual(['a) b) c)', '(I) (II) (III)']);
    /* One the document has already, for the item behind them. */
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await selectWord(page);
    await openMenu(page, 'Numbering options');
    await cell(page, 'Document Number Formats', '(I) (II) (III)').click();
    expect(await markers(page)).toEqual(['a)', '(I)', '(II)', '(III)']);
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['a)', '(I)', '(II)', '(III)']);
    expect(await markers(page)).toEqual(['a)', '(I)', '(II)', '(III)']);
});

test('a list with several levels, and out of the list again', async ({ page }) => {
    await typeLines(page, ['one', 'two', 'three', 'four']);
    await page.keyboard.press('Control+a');
    await openMenu(page, 'Numbering options');
    await cell(page, LEVELS, '1. 1.1. 1.1.1.').click();
    expect(await markers(page)).toEqual(['1.', '2.', '3.', '4.']);
    const demote = async (line: number, times: number) => {
        await page.keyboard.press('Control+Home');
        for (let i = 0; i < line; i += 1) await page.keyboard.press('ArrowDown');
        await page.keyboard.press('Home');
        for (let i = 0; i < times; i += 1) await page.keyboard.press('Tab');
        await settle(page);
    };
    await page.locator(INPUT).focus();
    await demote(1, 1);
    await demote(2, 2);
    expect(await markers(page)).toEqual(['1.', '1.1.', '1.1.1.', '2.']);
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['1.', '1.1.', '1.1.1.', '2.']);
    expect(await markers(page)).toEqual(['1.', '1.1.', '1.1.1.', '2.']);

    /* With the keyboard, all levels at once: to the end of the menu, and up
     * over its last lines to the lists. */
    await page.keyboard.press('Control+Home');
    const arrow = await ribbonTool(page, 'Home', 'Numbering options');
    await arrow.focus();
    await page.keyboard.press('ArrowDown');
    await expect(cell(page, 'Numbering Library', '1. 2. 3.')).toBeFocused();
    await expect(cell(page, LEVELS, '1. 1.1. 1.1.1.')).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('End');
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowUp');
    await expect(cell(page, LEVELS, 'Four diamonds, arrowhead, square')).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(cell(page, LEVELS, '1) a) i)')).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await markers(page)).toEqual(['1)', 'a)', 'i)', '2)']);
    await openMenu(page, 'Bullet options');
    await cell(page, LEVELS, 'Four diamonds, arrowhead, square').click();
    expect(await markers(page)).toEqual(['❖', '➢', '▪', '❖']);
    await openMenu(page, 'Bullet options');
    await expect(cell(page, LEVELS, 'Four diamonds, arrowhead, square')).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await page.getByRole('menuitem', { name: 'None', exact: true }).click();
    expect(await markers(page)).toEqual([null, '➢', '▪', '❖']);
});

test('a bullet, with the keyboard, and any symbol as one', async ({ page }) => {
    await typeLines(page, ['one', 'two']);
    await page.keyboard.press('Control+a');
    const arrow = await ribbonTool(page, 'Home', 'Bullet options');
    await arrow.focus();
    await page.keyboard.press('ArrowDown');
    const sign = (name: string) => cell(page, 'Bullet Library', name);
    await expect(sign('Round bullet')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await expect(sign('Square bullet')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(arrow).toBeFocused();
    expect(await markers(page)).toEqual(['▪', '▪']);

    /* A bullet of a face the editor loads only when a document needs it. */
    const face = page.waitForResponse((r) => /Symbols2/.test(r.url()));
    await page.keyboard.press('ArrowDown');
    await expect(sign('Square bullet')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(sign('Check mark')).toBeFocused();
    await page.keyboard.press('Enter');
    expect(await markers(page)).toEqual(['✓', '✓']);
    expect((await face).ok()).toBe(true);

    /* Any other: the box of Insert > Symbol, behind the signs of the document
     * and the lists with several levels. */
    await page.keyboard.press('ArrowDown');
    await expect(sign('Check mark')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(cell(page, 'Document Bullets', 'Check mark')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: 'Define New Bullet…' })).toBeFocused();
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
    await typeLines(page, ['مقدمة', 'خاتمة']);
    await page.keyboard.press('Control+a');
    await openMenu(page, 'Numbering options');
    expect((await cells(page, 'Numbering Library')).slice(0, 11)).toEqual([
        '١. ٢. ٣.',
        'أ. ب. ت.',
        'أ. ب. ج.',
        '١ - ٢ - ٣ -',
        'أ - ب - ت -',
        '١) ٢) ٣)',
        'أ) ب) ت)',
        'أ) ب) ج)',
        '(١) (٢) (٣)',
        '(أ) (ب) (ت)',
        'I. II. III.',
    ]);
    await cell(page, 'Numbering Library', '١. ٢. ٣.').click();
    expect(await markers(page)).toEqual(['١.', '٢.']);

    /* The text ends at its indent; between it and the margin is the number. In
     * Arabic the bar ends at its place (#1233). */
    const text = await caretRectAt(page, block(0));
    const pt = (await page.evaluate(() => (window.devicePixelRatio || 1) * 96)) / 72;
    const right = (595.3 - 72) * pt;
    expect((right - text.x - text.w) / pt).toBeCloseTo(36, 0);
    const strip = async (from: number, to: number): Promise<number> => {
        const points = [];
        for (let x = from; x < to; x += 1) {
            for (let y = 0; y < text.h; y += 1) points.push({ x, y: text.y + y });
        }
        return (await pixels(page, points)).filter((p) => p && p[3] > 200 && p[1] < 110).length;
    };
    expect(await strip(text.x + text.w + 2, right)).toBeGreaterThan(5);
    expect(await strip(72 * pt, 100 * pt)).toBe(0);

    await choose(page, 'Numbering options', 'أ - ب - ت -');
    expect(await markers(page)).toEqual(['أ -', 'ب -']);
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['أ -', 'ب -']);
    expect(await markers(page)).toEqual(['أ -', 'ب -']);

    await openMenu(page, 'Numbering options');
    await cell(page, LEVELS, '١. ١.١. ١.١.١.').click();
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Home');
    await page.keyboard.press('Tab');
    expect(await markers(page)).toEqual(['١.', '١.١.']);
    await page.keyboard.press('Control+z');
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
