import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { mirrorRows } from './helpers/cells';
import { savedXml } from './helpers/outline';
import { block, caretRectsAt, client, inCell, openDocx, p, tbl, type Rect } from './helpers/tables';

/* Issue #185 — a table with a place of its own in the file (`<w:tblpPr>`)
 * stands there and the text of the paragraph behind it runs beside it. Real
 * clicks and keys; what is typed is read off the saved file. */

test.use({ viewport: { width: 1280, height: 1000 } });

const PLACE =
    '<w:tblpPr w:leftFromText="180" w:rightFromText="180" w:vertAnchor="text" ' +
    'w:horzAnchor="margin" w:tblpXSpec="right" w:tblpY="400"/>';
const TEXT = 'The quick brown fox jumps over the lazy dog near the river bank. '.repeat(14);

/** "above", the table at the right margin, the text beside it. */
async function open(page: Page): Promise<void> {
    const cells = [0, 1, 2, 3].map((r) => [0, 1].map((c) => p(`r${r}c${c}`)));
    const table = tbl([1600, 1600], cells).replace(
        '<w:tblGrid>',
        `<w:tblPr>${PLACE}<w:tblW w:w="3200" w:type="dxa"/></w:tblPr><w:tblGrid>`,
    );
    await boot(page);
    await openDocx(page, 'beside.docx', storedDocx(documentXml(p('above') + table + p(TEXT))));
    await settle(page);
}

async function clickAt(page: Page, x: number, y: number): Promise<void> {
    const at = await client(page, x, y);
    await page.mouse.click(at.x, at.y);
    await settle(page);
}

test('the text runs beside the table, and a click finds each of them', async ({ page }) => {
    await open(page);
    const [first, cell, last] = await caretRectsAt(page, [
        { steps: block(2) },
        { steps: inCell(block(1), 1, 0) },
        { steps: inCell(block(1), 3, 1) },
    ]);
    expect(cell!.x).toBeGreaterThan(first!.x + 200);
    expect(cell!.y).toBeGreaterThan(first!.y);
    /* The lines at the height of the table end in front of it. */
    const lines = await page.evaluate(
        async ({ path, end }) => {
            const at = (offset: number) => ({ path, offset });
            const sel = await (window as any).__dispatch({
                type: 'SET_SELECTION',
                range: { start: at(0), end: at(end) },
                caret: at(end),
            });
            return sel.rects as Rect[];
        },
        { path: { steps: block(2) }, end: TEXT.length },
    );
    const beside = lines.filter((r) => r.y > cell!.y && r.y + r.h < last!.y);
    expect(beside.length).toBeGreaterThan(0);
    for (const r of beside) expect(r.x + r.w).toBeLessThan(cell!.x);

    await clickAt(page, cell!.x + 1, cell!.y + cell!.h / 2);
    await page.keyboard.type('IN');
    await clickAt(page, first!.x + 60, cell!.y + cell!.h / 2);
    await page.keyboard.type('OUT');
    await settle(page);
    expect((await mirrorRows(page))[1]).toEqual(['INr1c0', 'r1c1']);
    const saved = await savedXml(page);
    expect(saved).toContain(PLACE);
    expect(saved.slice(saved.indexOf('</w:tbl>'))).toContain('OUT');
    expect(saved.slice(0, saved.indexOf('</w:tbl>'))).not.toContain('OUT');
});

test('Tab, Enter and Undo in it move the text, not the table', async ({ page }) => {
    await open(page);
    const place = { steps: inCell(block(1), 0, 0) };
    const [before] = await caretRectsAt(page, [place]);
    await clickAt(page, before!.x + 1, before!.y + before!.h / 2);
    await page.keyboard.press('Tab');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('more');
    await settle(page);
    expect((await mirrorRows(page))[0]).toEqual(['r0c0', 'r0c1|more']);
    const [after, below] = await caretRectsAt(page, [
        place,
        { steps: inCell(block(1), 1, 0) },
    ]);
    expect(after).toEqual(before);
    expect(below!.y).toBeGreaterThan(before!.y + 1.5 * before!.h);
    await clickAt(page, before!.x + 1, before!.y + before!.h / 2);
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect((await mirrorRows(page))[0]).toEqual(['r0c0', 'r0c1']);
});
