import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { block, caretRectAt, client, inCell, openDocx, p, tbl } from './helpers/tables';

/* Issue #1077 - Layout > Breaks > Text Wrapping Break: the text behind it goes
 * on below the pictures beside the line. Measured in Word for the web on 24
 * December 2026: a page of 300 x 280 pt, lines of 20 pt, an object of 80 x 70 pt
 * at the left and one of 80 x 110 pt at the right. */

const NS = 'http://schemas.openxmlformats.org/drawingml/2006';
const WPS = 'http://schemas.microsoft.com/office/word/2010/wordprocessingShape';
const EMU = 12_700;

/** A red shape 80 pt wide at the `side` edge of the text, `height` pt high,
 *  that the text runs around. */
const shape = (side: 'left' | 'right', height: number): string =>
    `<w:r><w:drawing><wp:anchor xmlns:wp="${NS}/wordprocessingDrawing" behindDoc="0" ` +
    `relativeHeight="${height}" simplePos="0" locked="0" layoutInCell="1" allowOverlap="1">` +
    '<wp:simplePos x="0" y="0"/>' +
    `<wp:positionH relativeFrom="margin"><wp:align>${side}</wp:align></wp:positionH>` +
    '<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>' +
    `<wp:extent cx="${80 * EMU}" cy="${height * EMU}"/><wp:wrapSquare wrapText="bothSides"/>` +
    `<wp:docPr id="${height}" name="${side}"/><a:graphic xmlns:a="${NS}/main">` +
    `<a:graphicData uri="${WPS}"><wps:wsp xmlns:wps="${WPS}"><wps:spPr>` +
    `<a:xfrm><a:off x="0" y="0"/><a:ext cx="${80 * EMU}" cy="${height * EMU}"/></a:xfrm>` +
    '<a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="D02020"/></a:solidFill>' +
    '<a:ln><a:noFill/></a:ln></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>' +
    '</wp:anchor></w:drawing></w:r>';

const LINES = '<w:spacing w:before="0" w:after="0" w:line="400" w:lineRule="exact"/>';
const PAGE =
    '<w:sectPr><w:pgSz w:w="6000" w:h="5600"/><w:pgMar w:top="0" w:right="0" w:bottom="0" ' +
    'w:left="0" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr>';
/** Both shapes beside `one two`. */
const BESIDE = documentXml(
    `<w:p><w:pPr>${LINES}</w:pPr>${shape('left', 70)}${shape('right', 110)}` +
        `<w:r><w:t>one two</w:t></w:r></w:p>${p('next', LINES)}${PAGE}`,
);
const BREAK = '<w:br w:type="textWrapping" w:clear="all"/>';
/** The two anchors (3 bytes each) and `one `. */
const BEHIND_ONE = 10;

async function open(page: Page, docx: Uint8Array, text: string): Promise<void> {
    await openDocx(page, 'break.docx', docx);
    await expect(page.locator('.a11y-mirror')).toContainText(text);
    await settle(page);
}

/** A real click where the caret stands at `offset` of block `steps`. */
async function clickAt(page: Page, steps: ReturnType<typeof block>, offset: number): Promise<void> {
    const at = await caretRectAt(page, steps, offset);
    await caretRectAt(page, block(1), 0);
    const spot = await client(page, at.x + 1, at.y + at.h / 2);
    await page.mouse.click(spot.x, spot.y);
    await settle(page);
}

/** Where the caret is drawn on its page, in points. */
async function caret(page: Page): Promise<{ x: number; y: number }> {
    await settle(page);
    return page.evaluate(() => {
        const { left, top } = document.querySelector<HTMLElement>('.editor-page .caret')!.style;
        return { x: parseFloat(left) * 0.75, y: parseFloat(top) * 0.75 };
    });
}

async function fromMenu(page: Page, name: RegExp): Promise<void> {
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Insert break' }).click();
    await page.getByRole('menuitem', { name }).click();
}

const near = (got: number, want: number, what: string): void =>
    expect(Math.abs(got - want), `${what}: ${got}, not ${want}`).toBeLessThan(0.8);

test('the text behind the break goes on below both pictures', async ({ page }) => {
    await boot(page);
    await open(page, storedDocx(BESIDE), 'one two');
    await clickAt(page, block(0), BEHIND_ONE);
    const before = await caret(page);
    expect(before.x, 'the line stands beside the left shape').toBeGreaterThan(80);

    /* An ordinary line break stays beside them. */
    await page.keyboard.press('Shift+Enter');
    near((await caret(page)).y - before.y, 20, 'a line break');
    await page.keyboard.press('Control+KeyZ');
    near((await caret(page)).y, before.y, 'undone');

    await fromMenu(page, /^Text Wrapping Break/);
    const below = await caret(page);
    near(below.y - before.y, 110, 'the lower end of the deeper shape');
    expect(below.x, 'the whole line is free there').toBeLessThan(2);
    /* The document has the keyboard again. */
    await page.keyboard.type('X');
    await settle(page);

    const file = await saveFile(page);
    const xml = readZipEntry(file, 'word/document.xml');
    expect(xml).toContain(BREAK);
    expect(xml.replace(/<[^>]+>/g, '|').replace(/\|+/g, '|')).toContain('|one |Xtwo|next|');

    /* The file shows the same here again. */
    await open(page, new Uint8Array(file), 'Xtwo');
    await clickAt(page, block(0), BEHIND_ONE);
    near((await caret(page)).y, before.y, 'in front of the break');
    await page.keyboard.press('ArrowRight');
    near((await caret(page)).y - before.y, 110, 'behind it');

    /* Backspace takes it, like any line break; Undo brings it back whole. */
    await page.keyboard.press('Backspace');
    near((await caret(page)).y, before.y, 'one line again');
    await page.keyboard.press('Control+KeyZ');
    await settle(page);
    expect(readZipEntry(await saveFile(page), 'word/document.xml')).toContain(BREAK);
});

test('it goes into a table, where the other breaks do not', async ({ page }) => {
    await boot(page);
    await open(page, storedDocx(documentXml(tbl([4000], [[p('cell')]]) + p('after'))), 'after');
    await clickAt(page, inCell(block(0), 0, 0), 4);
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Insert break' }).click();
    await expect(page.getByRole('menuitem', { name: /^Page Break/ })).toBeDisabled();
    const entry = page.getByRole('menuitem', { name: /^Text Wrapping Break/ });
    await expect(entry).toBeEnabled();
    await entry.click();
    await page.keyboard.type('X');
    await settle(page);
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(xml.slice(0, xml.indexOf('</w:tbl>'))).toContain(BREAK);
    expect(xml.replace(/<[^>]+>/g, '|').replace(/\|+/g, '|')).toContain('|cell|X|after|');
});
