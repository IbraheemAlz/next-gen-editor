import { test, expect } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import {
    block,
    caretRectAt,
    client,
    drag,
    inCell,
    openDocx,
    p,
    selectionBoxes,
    tbl,
    type Step,
} from './helpers/tables';

/* Issue #607 — a table nested two levels deep stays inside its host cell.
 * The document is three autofit tables of one grid (180 pt + 90 pt) nested
 * in each other's first cell. Only the outermost grew: the innermost was
 * painted 100 pt past its host, over the middle table's second cell.
 *
 * The evidence is what the user sees selected: a mouse drag over the
 * innermost table highlights its cells (`.selection-rect`, one box per
 * line, as wide as its cell), and a click into the middle table's second
 * cell puts the caret right of all of them. `__dispatch` only reads the
 * points to click (setup). */

test.use({ viewport: { width: 1280, height: 1000 } });

const G = [3600, 1800];
const level = (name: string, inner = ''): string =>
    tbl(G, [[p(`${name} left`) + inner, p(`${name} right`)]]);

const OUTER = block(1);
const MIDDLE: Step[] = inCell(OUTER, 0, 0, 1);
const INNER: Step[] = inCell(MIDDLE, 0, 0, 1);

test('the innermost table ends before the middle table’s next cell', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    const body = p('intro') + level('outer', level('middle', level('inner'))) + p('outro');
    await openDocx(page, 'three-deep.docx', storedDocx(documentXml(`${body}<w:sectPr/>`)));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('inner right');

    /* Highlight the innermost table's two cells, then the middle table's. */
    const cells = async (table: Step[]): Promise<{ left: number; right: number }> => {
        const a = await caretRectAt(page, inCell(table, 0, 0), 1);
        const b = await caretRectAt(page, inCell(table, 0, 1), 1);
        await caretRectAt(page, block(0));
        await drag(page, { x: a.x, y: a.y + a.h / 2 }, { x: b.x, y: b.y + b.h / 2 });
        const n = await page
            .locator('.editor-page[data-page-index="0"] .selection-rect')
            .count();
        const boxes = await selectionBoxes(page, n);
        return {
            left: Math.min(...boxes.map((r) => r.x)),
            right: Math.max(...boxes.map((r) => r.x + r.w)),
        };
    };
    const inner = await cells(INNER);

    /* A real click on the middle table's second cell, then on the outer's:
       each caret is right of everything nested in the cell before it. */
    for (const [table, name] of [
        [MIDDLE, 'middle'],
        [OUTER, 'outer'],
    ] as const) {
        const at = await caretRectAt(page, inCell(table, 0, 1), 1);
        await caretRectAt(page, block(0));
        const pt = await client(page, at.x, at.y + at.h / 2);
        await page.mouse.click(pt.x, pt.y);
        await page.keyboard.press('Home');
        await settle(page);
        const caret = await page.locator('.caret').evaluate((el) => el.getBoundingClientRect().left);
        expect(caret, `the ${name} table's second cell starts after the innermost table`)
            .toBeGreaterThanOrEqual(inner.right - 0.5);
        await page.keyboard.type(`${name[0]}!`);
        expect(await documentText(page)).toContain(`${name[0]}!${name} right`);
        await page.locator('textarea[data-nge-hidden-input]').focus();
    }

    /* The whole construction stays on the page. */
    const outer = await cells(OUTER);
    const card = (await page.locator('.editor-page[data-page-index="0"]').boundingBox())!;
    const margin = inner.left - card.x;
    expect(outer.right, 'inside the right margin').toBeLessThanOrEqual(
        card.x + card.width - margin / 2,
    );
});
