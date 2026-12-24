import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, inCell, p, type Step } from './helpers/tables';

/* Issue #1019 — text without a colour of its own is black on a light ground
 * and white on a dark one, on the page and in the caret, and the file goes on
 * saying nothing. Issue #1026 — the highlight tool writes Word's highlight,
 * and "no highlight" switches off what a style gives. */

const cell = (fill: string, text: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/><w:shd w:val="clear" w:color="auto" w:fill="${fill}"/></w:tcPr>${p(text)}</w:tc>`;

const TABLE =
    '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>' +
    '<w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>' +
    `<w:tr>${cell('1F3864', 'dark')}${cell('DDEBF7', 'light')}</w:tr></w:tbl>`;

async function open(page: Page, body: string, text: string): Promise<void> {
    await boot(page);
    await openThroughFileMenu(page, Buffer.from(storedDocx(documentXml(body))));
    await expect.poll(() => documentText(page)).toContain(text);
    await settle(page);
}

const caretColour = (page: Page) =>
    page.evaluate(() => getComputedStyle(document.querySelector('.caret')!).backgroundColor);

/** The lightest and the darkest pixel (0-255) of the text at `steps`. */
async function inkRange(page: Page, steps: Step[], letters: number): Promise<[number, number]> {
    const from = await caretRectAt(page, steps, 0);
    const to = await caretRectAt(page, steps, letters);
    const points = [];
    for (let y = from.y; y < from.y + from.h; y += 1) {
        for (let x = from.x; x < to.x; x += 1) points.push({ x, y });
    }
    const px: Array<number[] | null> = await page.evaluate(
        (pts) => (window as any).__engineClient.probePagePixels(0, pts),
        points,
    );
    const luma = px.map((c) => 0.299 * c![0]! + 0.587 * c![1]! + 0.114 * c![2]!);
    return [Math.max(...luma), Math.min(...luma)];
}

test('text without a colour is white in a dark cell, black in a light one', async ({ page }) => {
    await open(page, TABLE + p('after'), 'after');
    const [white] = await inkRange(page, inCell(block(0), 0, 0), 4);
    expect(white).toBeGreaterThan(200);
    const [, black] = await inkRange(page, inCell(block(0), 0, 1), 5);
    expect(black).toBeLessThan(60);

    /* The caret and what is typed follow the cell the click lands in. */
    const at = await caretRectAt(page, inCell(block(0), 0, 0), 4);
    const spot = await client(page, at.x - 2, at.y + at.h / 2);
    await page.mouse.click(spot.x, spot.y);
    await settle(page);
    await expect.poll(() => caretColour(page)).toBe('rgb(255, 255, 255)');
    await page.keyboard.press('End');
    await page.keyboard.type('er');
    await expect.poll(() => documentText(page)).toContain('darker');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(xml).toContain('darker');
    expect(xml).not.toContain('<w:color');
});

test('the highlight tool writes Word’s highlight, and takes it away again', async ({ page }) => {
    await open(page, p('marked text'), 'marked');
    const save = async () => partXml(await saveThroughFileMenu(page), 'word/document.xml');
    const pick = async (what: string) => {
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+a');
        await settle(page);
        await openTab(page, 'Home');
        await page.locator('.nge-color__trigger[aria-label="Highlight colour"]').click();
        await page.locator('.nge-color__popover').locator(what).click();
        await settle(page);
    };
    await pick('.nge-color__cell[aria-label="#ffff00"]');
    const yellow = await save();
    expect(yellow).toContain('<w:highlight w:val="yellow"/>');
    expect(yellow).not.toContain('<w:shd');

    await pick('button:text-is("Clear")');
    const none = await save();
    /* No style colours the text: nothing is left that says so (#1199). */
    expect(none).toContain('marked text');
    expect(none).not.toContain('<w:highlight');
    expect(none).not.toContain('<w:shd');
});
