import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { docxPackage, sectPr, REL } from './helpers/picture-docx';
import { openDocx, p, tbl } from './helpers/tables';

/* Issues #637 / #638 — the end of a document (or a header) whose file ENDS in a
 * table. Ctrl+End, Select All and Shift+Down stopped at the last top-level
 * paragraph, above the table; and where the table's right-hand column is
 * merged over its rows, the last cell in file order is a continuation that
 * is never laid out, so the caret was drawn somewhere else while the typed
 * text went into an invisible paragraph. Since issue #1452 the end is the
 * empty line below the table, as in Word.
 *
 * Real keys on the hidden textarea and a real double-click on the header;
 * the accessibility mirror (one `<td>` per laid-out cell), the caret
 * overlay and the clipboard text are the evidence. */

test.use({ viewport: { width: 1280, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';
const RESTART = '<w:vMerge w:val="restart"/>';
const CONTINUE = '<w:vMerge/>';

/** `a0 | logo` over `a1 | (merged)`. */
const MERGED = tbl(
    [3000, 3000],
    [
        [p('a0'), [RESTART, p('logo')]],
        [p('a1'), [CONTINUE, '<w:p/>']],
    ],
);
const PLAIN = tbl(
    [3000, 3000],
    [
        [p('a0'), p('b0')],
        [p('a1'), p('b1')],
    ],
);

const cell = (page: Page, row: number, col: number) =>
    page.locator(`.a11y-mirror td[role="gridcell"][data-row="${row}"][data-col="${col}"]`);

async function press(page: Page, key: string): Promise<void> {
    await page.keyboard.press(key);
    await settle(page);
}

/** The caret overlay's top (client px). */
async function caretTop(page: Page): Promise<number> {
    await settle(page);
    return page.locator('.caret').evaluate((el) => el.getBoundingClientRect().top);
}

/** The selected text, read without moving the selection. */
async function selectedText(page: Page): Promise<string> {
    return page.evaluate(async () => {
        const clip = await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return clip.type === 'CLIPBOARD_PAYLOAD' ? (clip.plain as string) : `<${clip.type}>`;
    });
}

async function open(page: Page, table: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'ends-in-table.docx', storedDocx(documentXml(`${p('lead')}${table}<w:sectPr/>`)));
    await expect(cell(page, 1, 0)).toHaveText('a1', { timeout: 15_000 });
    await page.locator(INPUT).focus();
    await press(page, 'Control+Home');
}

test('Ctrl+End types into the line below the table; Shift+Down extends to it', async ({ page }) => {
    await open(page, PLAIN);
    await press(page, 'Control+End');
    const below = await caretTop(page);
    await press(page, 'ArrowUp');
    expect(await caretTop(page), 'the caret was drawn below the table').toBeLessThan(below - 10);
    await page.keyboard.type('!');
    await expect(cell(page, 1, 0)).toHaveText('!a1');

    /* On the last line, Shift+Down extends forward to the story's end. */
    await press(page, 'Control+End');
    await page.keyboard.type('end');
    await press(page, 'Home');
    await press(page, 'Shift+ArrowDown');
    expect(await selectedText(page)).toBe('end');
});

test('a merged right-hand column: Up from the line below lands in a cell that is laid out', async ({
    page,
}) => {
    await open(page, MERGED);
    await press(page, 'Control+End');
    const below = await caretTop(page);
    await page.keyboard.type('this line is so long that its end is under the logo, in the right half');
    await press(page, 'ArrowUp');
    expect(await caretTop(page), 'the caret is drawn in the table').toBeLessThan(below - 10);
    await page.keyboard.type('!');
    await expect(cell(page, 0, 1)).toHaveText('logo!');
    await expect(cell(page, 1, 0)).toHaveText('a1');
});

test('Select All covers the trailing table; Delete removes it, undo restores it', async ({
    page,
}) => {
    await open(page, MERGED);
    await press(page, 'ControlOrMeta+a');
    const all = await selectedText(page);
    for (const t of ['lead', 'a0', 'logo', 'a1']) expect(all).toContain(t);

    await press(page, 'Delete');
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(0);
    expect(await documentText(page)).toBe('');
    await page.locator(INPUT).focus();
    await press(page, 'ControlOrMeta+z');
    await expect(cell(page, 1, 0)).toHaveText('a1');
});

test('a letterhead header (one table, merged right-hand column): Ctrl+End stays on the page', async ({
    page,
}) => {
    await boot(page);
    const docx = docxPackage({
        body: p('body text') + sectPr(2880, '<w:headerReference w:type="default" r:id="rId1"/>'),
        docRels: [['rId1', `${REL}header`, 'header1.xml']],
        header: { xml: MERGED, rels: [] },
    });
    await openDocx(page, 'letterhead.docx', docx);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('body text');

    /* Double-click the header band (1/2 in from the page top). */
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    const box = (await canvas.boundingBox())!;
    await page.mouse.dblclick(box.x + box.width / 4, box.y + 60);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await press(page, 'Control+Home');
    const top = await caretTop(page);
    await press(page, 'Control+End');
    expect(await caretTop(page), 'drawn below both rows').toBeGreaterThan(top + 20);
    await page.keyboard.type('Z');
    await press(page, 'ControlOrMeta+a');
    expect(await selectedText(page)).toMatch(/a1\s*\nZ$/);
});
