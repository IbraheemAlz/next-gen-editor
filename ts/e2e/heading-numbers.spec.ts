import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { newDocument, openFile, saveFile } from './helpers/files';
import { packageMarkers, shownMarkers } from './helpers/lists';
import { block, caretRectAt } from './helpers/tables';

/* Issue #1224 — headings that number themselves (1, 1.1, 1.1.1, "Chapter 1"),
 * and issue #1222 — a list that starts at any number: chosen with the mouse
 * and the keyboard, saved and opened again. What Word will count in the saved
 * file is read by `packageMarkers`, which shares nothing with the engine. */

const INPUT = 'textarea[data-nge-hidden-input]';
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const MENU = 'Numbered headings';

const markers = async (page: Page): Promise<Array<string | null>> => {
    await settle(page);
    return (await shownMarkers(page)).map((l) => l.marker);
};

const inPackage = (saved: Buffer): Array<string | null> =>
    packageMarkers(saved).map((l) => l.marker);

async function style(page: Page, name: string): Promise<void> {
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitemradio', { name, exact: true }).click();
    await settle(page);
    await page.locator(INPUT).focus();
}

/** One paragraph per line, those with a level in the heading style of it. */
async function report(page: Page, lines: ReadonlyArray<readonly [string, number?]>): Promise<void> {
    for (const [at, [text, level]] of lines.entries()) {
        if (at > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(text);
        if (level !== undefined) await style(page, `Heading ${level}`);
    }
}

const REPORT = [
    ['Introduction', 1],
    ['Why this report.'],
    ['Scope', 2],
    ['Limits', 3],
    ['Results', 1],
    ['Figures', 2],
] as const;

async function choose(page: Page, name: string): Promise<void> {
    await settle(page);
    await (await ribbonTool(page, 'Home', MENU)).click();
    await page.getByRole('menuitemradio', { name, exact: true }).click();
    await settle(page);
}

async function reopen(page: Page): Promise<Buffer> {
    const saved = await saveFile(page);
    await openFile(page, { name: 'report.docx', mimeType: DOCX, buffer: saved });
    await page.locator(INPUT).focus();
    return saved;
}

test.beforeEach(async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.locator(INPUT).focus();
});

test('every heading has its number, the ones to come too', async ({ page }) => {
    await report(page, REPORT);
    await choose(page, '1, 1.1, 1.1.1');
    await expect(page.locator(INPUT)).toBeFocused();
    const numbered = ['1', null, '1.1', '1.1.1', '2', '2.1'];
    expect(await markers(page)).toEqual(numbered);

    /* The next one, made now; and the text behind it has none. */
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('Outlook');
    expect(await markers(page)).toEqual([...numbered, null]);
    await style(page, 'Heading 1');
    expect(await markers(page)).toEqual([...numbered, '3']);

    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual([...numbered, '3']);
    expect(await markers(page)).toEqual([...numbered, '3']);
    /* The styles say it, no heading does. */
    expect(readZipEntry(saved, 'word/document.xml')).not.toContain('<w:numPr>');
    expect(readZipEntry(saved, 'word/numbering.xml')).toContain('<w:pStyle w:val="Heading1"/>');

    await choose(page, 'Chapter 1, 1.1, 1.1.1');
    const chapters = ['Chapter 1', null, '1.1', '1.1.1', 'Chapter 2', '2.1', 'Chapter 3'];
    expect(await markers(page)).toEqual(chapters);
    expect(inPackage(await reopen(page))).toEqual(chapters);
    await (await ribbonTool(page, 'Home', MENU)).click();
    await expect(page.locator('[role="menuitemradio"][aria-checked="true"]')).toHaveAccessibleName(
        'Chapter 1, 1.1, 1.1.1',
    );
    await page.getByRole('menuitemradio', { name: 'None', exact: true }).click();
    expect((await markers(page)).filter((m) => m !== null)).toEqual([]);
    await page.keyboard.press('Control+z');
    expect(await markers(page)).toEqual(chapters);
});

test('with the keyboard: the menu, and Tab for the next level', async ({ page }) => {
    await report(page, REPORT);
    await page.keyboard.press('Control+Home');
    const button = await ribbonTool(page, 'Home', MENU);
    await button.focus();
    await page.keyboard.press('ArrowDown');
    const none = page.getByRole('menuitemradio', { name: 'None', exact: true });
    await expect(none).toBeFocused();
    await expect(none).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(page.locator(INPUT)).toBeFocused();
    expect(await markers(page)).toEqual(['1', null, '1.1', '1.1.1', '2', '2.1']);

    /* In front of "Results": it is a Heading 2, as in Word for the web. */
    const box = page.locator('.nge-styles__trigger');
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    await page.keyboard.press('Tab');
    expect(await markers(page)).toEqual(['1', null, '1.1', '1.1.1', '1.2', '1.3']);
    await expect(box).toContainText('Heading 2');
    await page.keyboard.press('Shift+Tab');
    expect(await markers(page)).toEqual(['1', null, '1.1', '1.1.1', '2', '2.1']);
    await expect(box).toContainText('Heading 1');

    /* Number off one heading alone: the numbering button on its list. */
    await (await ribbonTool(page, 'Home', 'Numbering options')).click();
    await page.getByRole('menuitem', { name: 'None', exact: true }).click();
    expect(await markers(page)).toEqual(['1', null, '1.1', '1.1.1', null, '1.2']);
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['1', null, '1.1', '1.1.1', null, '1.2']);
    expect(await markers(page)).toEqual(['1', null, '1.1', '1.1.1', null, '1.2']);
});

test('the contents and the navigation pane say the numbers', async ({ page }) => {
    await page.keyboard.type('Contents');
    await page.keyboard.press('Enter');
    await report(page, REPORT);
    await choose(page, 'Chapter 1, 1.1, 1.1.1');
    await page.keyboard.press('Control+Home');
    await (await ribbonTool(page, 'References', 'Table of Contents')).click();
    await settle(page);
    const lines = (await documentText(page)).split('\n');
    expect(lines.filter((l) => /\t\d+$/.test(l))).toEqual([
        'Chapter 1\tIntroduction\t1',
        '1.1\tScope\t1',
        '1.1.1\tLimits\t1',
        'Chapter 2\tResults\t1',
        '2.1\tFigures\t1',
    ]);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+f');
    await page.getByRole('tab', { name: 'Headings' }).click();
    const list = page.getByRole('list', { name: 'Headings' }).getByRole('button');
    await expect(list.first()).toHaveText(/^Chapter 1\s+Introduction$/);
    await expect(list.nth(4)).toHaveText(/^2\.1\s+Figures$/);
});

test('an Arabic report: its numbers first, right of the text', async ({ page }) => {
    await report(page, [['مقدمة', 1], ['الأهداف', 2], ['النتائج', 1]]);
    await (await ribbonTool(page, 'Home', MENU)).click();
    const names = await page
        .getByRole('menuitemradio')
        .evaluateAll((all) => all.map((item) => item.getAttribute('aria-label')));
    expect(names).toEqual([
        null,
        '١, ١.١, ١.١.١',
        'الفصل ١, ١.١, ١.١.١',
        '1, 1.1, 1.1.1',
        'الفصل 1, 1.1, 1.1.1',
        'Chapter 1, 1.1, 1.1.1',
    ]);
    await page.getByRole('menuitemradio', { name: '١, ١.١, ١.١.١' }).first().click();
    expect(await markers(page)).toEqual(['١', '١.١', '٢']);

    /* The number at the margin, the text left of it, both levels; the bar ends
     * where the text does (#1233). */
    const pt = (await page.evaluate(() => (window.devicePixelRatio || 1) * 96)) / 72;
    const right = (595.3 - 72) * pt;
    for (const [at, room] of [[0, 21.6], [1, 28.8]] as const) {
        const text = await caretRectAt(page, block(at));
        expect((right - text.x - text.w) / pt).toBeCloseTo(room, 0);
    }

    await choose(page, 'الفصل ١, ١.١, ١.١.١');
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['الفصل ١', '١.١', 'الفصل ٢']);
    expect(await markers(page)).toEqual(['الفصل ١', '١.١', 'الفصل ٢']);
});

test('a list starts at the number that is typed', async ({ page }) => {
    await (await ribbonTool(page, 'Home', 'Numbered list')).click();
    await page.locator(INPUT).focus();
    await report(page, [['one'], ['two'], ['three']]);
    expect(await markers(page)).toEqual(['1.', '2.', '3.']);

    /* The second item, with the mouse. */
    await page.keyboard.press('ArrowUp');
    await (await ribbonTool(page, 'Home', 'Numbering options')).click();
    await page.getByRole('menuitem', { name: 'Start at…', exact: true }).click();
    const box = page.getByRole('textbox', { name: 'Number of this item' });
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('2');
    await box.fill('32768');
    await page.getByRole('button', { name: 'OK', exact: true }).click();
    await expect(page.getByRole('alert').filter({ hasText: 'Enter a number from 0 to 32767.' })).toBeVisible();
    expect(await markers(page)).toEqual(['1.', '2.', '3.']);
    await box.fill('12');
    await page.getByRole('button', { name: 'OK', exact: true }).click();
    await expect(box).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    expect(await markers(page)).toEqual(['1.', '12.', '13.']);

    /* With the keyboard, in Arabic digits; Escape leaves it as it is. */
    const start = async () => {
        await (await ribbonTool(page, 'Home', 'Numbering options')).focus();
        await page.keyboard.press('ArrowDown');
        await expect(page.getByRole('menuitem', { name: 'Start at…', exact: true })).toBeEnabled();
        await page.keyboard.press('End');
        await page.keyboard.press('ArrowUp');
        await page.keyboard.press('Enter');
        await expect(box).toBeFocused();
    };
    await start();
    await page.keyboard.press('Escape');
    await expect(box).toHaveCount(0);
    expect(await markers(page)).toEqual(['1.', '12.', '13.']);
    await start();
    await page.keyboard.type('٥');
    await page.keyboard.press('Enter');
    expect(await markers(page)).toEqual(['1.', '5.', '6.']);
    const saved = await reopen(page);
    expect(inPackage(saved)).toEqual(['1.', '5.', '6.']);
    expect(await markers(page)).toEqual(['1.', '5.', '6.']);
});
