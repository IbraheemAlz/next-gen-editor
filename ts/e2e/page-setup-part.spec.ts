import { test, expect, type Page } from '@playwright/test';
import { mirrorRows, press } from './helpers/cells';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { applyPageSetup, applyToEntries, openPageSetup } from './helpers/page-setup';
import { partXml, saveThroughFileMenu, setTracking } from './helpers/review';
import { openDocx, p, tbl } from './helpers/tables';

/* Issue #1076 - Page Setup > Apply to "This point forward" and "Selected
 * text", by mouse and keyboard: the pages, the caret, one Undo, and the file.
 * That "This point forward" reaches to the end of the document is Word's
 * documented behaviour, not measured. */

const PAGE =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
    'w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>';

async function open(page: Page, body: string, shows: string): Promise<string> {
    const source = documentXml(body + PAGE);
    await boot(page);
    await openDocx(page, 'part.docx', storedDocx(source));
    await expect(page.locator('.a11y-mirror')).toContainText(shows);
    await press(page, 'Control+Home');
    return source;
}

/** The page cards: `P` upright, `L` on the long side; the caret's in brackets. */
const cards = (page: Page): Promise<string> =>
    page.evaluate(() => {
        const cards = [...document.querySelectorAll('.editor-page')];
        const way = (el: Element) => {
            const { width, height } = el.getBoundingClientRect();
            const name = width > height ? 'L' : 'P';
            return el.querySelector('.caret') ? `(${name})` : name;
        };
        return cards.map(way).join(' ');
    });

const saved = async (page: Page): Promise<string> =>
    partXml(await saveThroughFileMenu(page), 'word/document.xml');

/** Page Setup: landscape for `applyTo`. */
async function turn(page: Page, applyTo: string): Promise<void> {
    const d = await openPageSetup(page);
    await d.getByRole('radio', { name: 'Landscape' }).click();
    await d.getByLabel('Apply to').selectOption({ label: applyTo });
    await applyPageSetup(page);
}

test('the pages from the caret on, in one step', async ({ page }) => {
    const source = await open(page, p('One.') + p('Two and more.') + p('Three.'), 'Three.');
    await press(page, 'ArrowDown');
    const d = await openPageSetup(page);
    expect(await applyToEntries(d)).toEqual(['Whole document', 'This point forward']);
    await d.getByLabel('Apply to').selectOption({ label: 'This point forward' });
    await expect(d.getByRole('status')).toContainText('Everything from the cursor on gets');
    await d.getByRole('radio', { name: 'Landscape' }).click();
    await applyPageSetup(page);

    await expect.poll(() => cards(page)).toBe('P (L)');
    /* The caret still stands in front of its text. */
    await page.keyboard.type('Here: ');
    await expect(page.locator('.a11y-mirror')).toContainText('Here: Two and more.');
    await press(page, 'Control+z');
    const xml = await saved(page);
    expect(xml.match(/<w:sectPr/g)).toHaveLength(2);
    expect(xml.match(/w:orient="landscape"/g)).toHaveLength(1);

    /* There are sections now. */
    expect(await applyToEntries(await openPageSetup(page))).toEqual([
        'This section',
        'This point forward',
        'Whole document',
    ]);
    await page.keyboard.press('Escape');
    await press(page, 'Control+z');
    await expect.poll(() => cards(page)).toBe('(P)');
    expect(await saved(page)).toBe(source);
    await openTab(page, 'Home');
    await expect(page.getByRole('button', { name: 'Undo', exact: true })).toBeDisabled();
});

test('the selected Arabic text gets a page of its own and stays selected', async ({ page }) => {
    const rtl = '<w:bidi/>';
    const lines = ['الفقرة الأولى', 'جدول عريض هنا', 'الفقرة الأخيرة'];
    await open(page, lines.map((text) => p(text, rtl)).join(''), 'الأخيرة');
    await press(page, 'ArrowDown');
    await press(page, 'Shift+End');
    expect(await applyToEntries(await openPageSetup(page))).toEqual([
        'Whole document',
        'Selected text',
    ]);
    await page.keyboard.press('Escape');
    await turn(page, 'Selected text');
    await expect.poll(() => cards(page)).toBe('P (L) P');
    await page.keyboard.type('بديل');
    await settle(page);
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror).not.toContainText('جدول');
    await expect(mirror).toContainText('بديل');
    await press(page, 'Control+z');
    await press(page, 'Control+z');
    await expect.poll(() => cards(page)).toBe('(P)');
});

test('not from inside a table; its selected cells take it along whole', async ({ page }) => {
    const row = ['a', 'b'].map((text) => p(text));
    await open(page, p('Before.') + tbl([4500, 4500], [row]) + p('Behind.'), 'Behind.');
    await press(page, 'ArrowDown');
    expect(await applyToEntries(await openPageSetup(page))).toEqual([
        'Whole document',
        '[This point forward (not inside a table)]',
    ]);
    await page.keyboard.press('Escape');
    /* The table is on its own page; the text around it is on the others. */
    await press(page, 'Shift+ArrowRight');
    await turn(page, 'Selected text');
    await expect.poll(() => cards(page)).toBe('P (L) P');
    expect(await mirrorRows(page)).toEqual([['a', 'b']]);
});

test('in review mode the breaks and the pages are changes that can be rejected', async ({
    page,
}) => {
    const source = await open(page, p('One.') + p('Two.') + p('Three.'), 'Three.');
    await setTracking(page, true);
    await press(page, 'ArrowDown');
    await press(page, 'Shift+End');
    await turn(page, 'Selected text');
    await expect.poll(() => cards(page)).toBe('P (L) P');
    await setTracking(page, false);
    await (await ribbonTool(page, 'Review', 'Reject all revisions')).click();
    await settle(page);
    await expect.poll(() => cards(page)).toMatch(/^\(?P\)?$/);
    expect(await saved(page)).toBe(source);
});
