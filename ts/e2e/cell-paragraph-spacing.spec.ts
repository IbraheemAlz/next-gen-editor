import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import {
    caretRectAt,
    client,
    drag,
    inCell,
    block,
    openDocx,
    p,
    selectionBoxes,
    tbl,
} from './helpers/tables';

/* Issue #623 — space before / after inside table cells. A cell stacked its
 * paragraphs edge to edge, so a table on Word's default template (Normal =
 * 8 pt after) had shorter rows than Word's, and giving a cell paragraph a
 * style with spacing changed nothing. The rows now carry it, the first
 * paragraph's space-before and the last one's space-after included, and an
 * explicit `w:after="0"` (Word's headings, "No Spacing", "Table Grid")
 * switches it off.
 *
 * Everything under test goes through the REAL UI: the File menu opens the
 * document, the Styles dropdown sets the spacing (`Heading 1` = 12 pt
 * before, 24 pt after; `Heading 2` = 0 after), a mouse drag over the page canvas selects cells
 * and the selection overlay's boxes — one per cell, the whole cell (#1130) —
 * give the row heights; a real click lands in the gap. `__dispatch` only
 * reads a click target's caret rect (setup). */

test.use({ viewport: { width: 1280, height: 1000 } });

const STYLES = stylesXml(
    '<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>' +
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:qFormat/>' +
        '<w:pPr><w:spacing w:before="240" w:after="480"/></w:pPr></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:qFormat/>' +
        '<w:pPr><w:spacing w:after="0"/></w:pPr></w:style>',
);

const BODY =
    p('intro') +
    tbl(
        [3000, 3000],
        [
            [p('A1'), p('B1')],
            [p('A2'), p('B2')],
        ],
    ) +
    p('outro') +
    '<w:sectPr/>';

const TABLE = block(1);

async function applyStyle(page: Page, label: string): Promise<void> {
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitemradio', { name: label }).click();
    await settle(page);
}

/** Drag from cell A1 to cell B2: the heights of row 1 and of row 2, in pt. */
async function rows(page: Page, ptPx: number): Promise<[number, number]> {
    const a = await caretRectAt(page, inCell(TABLE, 0, 0), 1);
    const b = await caretRectAt(page, inCell(TABLE, 1, 1), 1);
    await caretRectAt(page, block(0));
    await drag(page, { x: a.x, y: a.y + a.h / 2 }, { x: b.x, y: b.y + b.h / 2 });
    const boxes = await selectionBoxes(page, 4);
    const left = Math.min(...boxes.map((r) => r.x));
    const column = boxes.filter((r) => r.x - left < 1);
    expect(column, 'one box per row in the first column').toHaveLength(2);
    const [first, second] = column as [(typeof column)[0], (typeof column)[0]];
    return [first.h / ptPx, second.h / ptPx];
}

async function clickIn(page: Page, x: number, y: number): Promise<void> {
    const at = await client(page, x, y);
    await page.mouse.click(at.x, at.y);
    await settle(page);
}

test('a style with spacing makes the row taller; the gap belongs to its paragraph', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await openDocx(page, 'spaced-cells.docx', storedDocx(documentXml(BODY), STYLES));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('outro');

    /* CSS px per pt: the intro's caret sits on the page's left margin
       (1 in), device px. */
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const ptPx = (await caretRectAt(page, block(0))).x / dpr / 72;

    /* Normal's 8 pt after, from the template: compared at the end with the
       rows that have none. */
    const plain = await rows(page, ptPx);

    /* Heading 1 on A1, through the Styles dropdown: 12 pt above it, 24 pt
       below it. */
    const a1 = await caretRectAt(page, inCell(TABLE, 0, 0), 1);
    await caretRectAt(page, block(2));
    await clickIn(page, a1.x, a1.y + a1.h / 2);
    await applyStyle(page, 'Heading 1');
    const heading = await rows(page, ptPx);
    expect(heading[0] - plain[0], '12 pt above and 24 pt under A1, no 8 pt').toBeCloseTo(28, 0);
    expect(heading[1], 'the other row is as it was').toBeCloseTo(plain[1], 0);
    const lower = await caretRectAt(page, inCell(TABLE, 0, 0), 1);
    expect((lower.y - a1.y) / dpr / ptPx, '12 pt above A1').toBeCloseTo(12, 0);
    /* The neighbour B1 did not move: the spacing is A1's. */
    const b1 = await caretRectAt(page, inCell(TABLE, 0, 1), 1);
    expect(b1.y / dpr / ptPx, 'B1 stays at the row top').toBeCloseTo(a1.y / dpr / ptPx, 0);

    /* A click 18 pt under A1's line — over row 2 before the fix — is in
       A1's space-after: typing continues A1. */
    const spaced = await caretRectAt(page, inCell(TABLE, 0, 0), 2);
    await caretRectAt(page, block(2));
    await clickIn(page, spaced.x + 20 * ptPx * dpr, spaced.y + spaced.h + 18 * ptPx * dpr);
    await page.keyboard.type('!');
    await expect(
        page.locator('.a11y-mirror td[role="gridcell"][data-row="0"][data-col="0"]'),
    ).toHaveText('A1!');

    /* Heading 2 says `w:after="0"`: the template's 8 pt are off. */
    const now = await caretRectAt(page, inCell(TABLE, 0, 0), 1);
    await clickIn(page, now.x, now.y + now.h / 2);
    await applyStyle(page, 'Heading 2');
    const none = await rows(page, ptPx);
    expect(none[0], 'B1 still holds the row').toBeCloseTo(plain[0], 0);
    const b = await caretRectAt(page, inCell(TABLE, 0, 1), 1);
    await clickIn(page, b.x, b.y + b.h / 2);
    await applyStyle(page, 'Heading 2');
    const flat = await rows(page, ptPx);
    expect(plain[0] - flat[0], 'Normal: 8 pt under A1; after = 0: none').toBeCloseTo(8, 0);
    expect(flat[1], 'row 2 keeps its 8 pt').toBeCloseTo(plain[1], 0);
});
