import { expect, test, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { clickCell, dragCells, press } from './helpers/cells';
import {
    block,
    caretRectAt,
    caretRectsAt,
    client,
    drag,
    inCell,
    openDocx,
    p,
    selectionBoxes,
    type Rect,
} from './helpers/tables';

/* Issue #1061 - turned text in a cell: "Text Direction" on the Table tab, and
 * a click, the caret, a selection and the arrow keys in text that runs up or
 * down. Real clicks and keys; the evidence is the page's own pixels, the
 * caret, the saved file and what one Ctrl+Z brings back. */

const TEXT = 'Words that run along the cell';
const MARGINS =
    '<w:tblCellMar>' +
    ['top', 'left', 'bottom', 'right'].map((s) => `<w:${s} w:w="100" w:type="dxa"/>`).join('') +
    '</w:tblCellMar>';

/** Two rows of three cells, 90 x 150 pt each; (0, 1) reads `TEXT`. */
function table(middle = ''): string {
    const cell = (text: string, pr = '') =>
        `<w:tc><w:tcPr><w:tcW w:w="1800" w:type="dxa"/>${pr}</w:tcPr>${p(text)}</w:tc>`;
    const row = (cells: string) =>
        `<w:tr><w:trPr><w:trHeight w:val="3000" w:hRule="exact"/></w:trPr>${cells}</w:tr>`;
    return (
        `<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/>${MARGINS}</w:tblPr>` +
        `<w:tblGrid>${'<w:gridCol w:w="1800"/>'.repeat(3)}</w:tblGrid>` +
        row(cell('left') + cell(TEXT, middle) + cell('right')) +
        row(cell('a') + cell('b') + cell('c')) +
        '</w:tbl>'
    );
}

async function open(page: Page, middle = ''): Promise<void> {
    await boot(page);
    const body = `${p('before')}${table(middle)}${p('after')}`;
    await openDocx(page, 'turned.docx', storedDocx(documentXml(body)));
    await settle(page);
}

const CELL = inCell(block(1), 0, 1);

async function turn(page: Page, name: string): Promise<void> {
    await (await ribbonTool(page, 'Table', 'Text direction')).click();
    await page.getByRole('menuitemradio', { name, exact: true }).click();
    await settle(page);
}

/** The way the cells' text runs, as the menu shows it. */
async function direction(page: Page): Promise<string[]> {
    await (await ribbonTool(page, 'Table', 'Text direction')).click();
    await settle(page);
    const on = page.getByRole('menuitemradio', { checked: true });
    await page.waitForTimeout(100);
    const names = await on.allTextContents();
    await page.keyboard.press('Escape');
    return names;
}

const middle = (r: Rect) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });

/** Click on the middle of the caret that stands before `offset`. */
async function clickAt(page: Page, offset: number): Promise<void> {
    const at = middle(await caretRectAt(page, CELL, offset));
    const { x, y } = await client(page, at.x, at.y);
    await page.mouse.click(x, y);
    await settle(page);
}

const savedXml = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');
const cellText = (xml: string) =>
    [...xml.split('</w:tc>')[1]!.matchAll(/<w:t[ >][^<]*/g)]
        .map((m) => m[0].slice(m[0].indexOf('>') + 1))
        .join('');

test('the text of a cell is turned, in the menu, on the page and in the file', async ({ page }) => {
    await open(page);
    await clickCell(page, [0, 1]);
    expect(await direction(page)).toEqual(['Horizontal']);

    const [first, tenth] = await caretRectsAt(page, [
        { steps: CELL, offset: 0 },
        { steps: CELL, offset: 5 },
    ]);
    expect(tenth!.x).toBeGreaterThan(first!.x + 10);

    await turn(page, 'Rotate all text 270°');
    const [low, high] = await caretRectsAt(page, [
        { steps: CELL, offset: 0 },
        { steps: CELL, offset: 5 },
    ]);
    expect(low!.w, 'the caret lies flat').toBeGreaterThan(3 * low!.h);
    expect(high!.y, 'the text runs up').toBeLessThan(low!.y - 10);
    expect(Math.abs(high!.x - low!.x)).toBeLessThan(1);
    /* Ink between the two carets, at the left of the cell. */
    const ink = async (a: Rect, b: Rect) => {
        const spots = [];
        for (let y = Math.min(a.y, b.y); y < Math.max(a.y, b.y); y += 2) {
            for (let x = a.x; x < a.x + a.w; x += 2) spots.push({ x: Math.round(x), y: Math.round(y) });
        }
        return (await pixels(page, spots)).filter((px) => px !== null && px[0] < 120).length;
    };
    expect(await ink(low!, high!)).toBeGreaterThan(10);
    expect(await direction(page)).toEqual(['Rotate all text 270°']);
    expect(await savedXml(page)).toContain('<w:textDirection w:val="btLr"/>');

    await turn(page, 'Rotate all text 90°');
    const [top, below] = await caretRectsAt(page, [
        { steps: CELL, offset: 0 },
        { steps: CELL, offset: 5 },
    ]);
    expect(below!.y, 'the text runs down').toBeGreaterThan(top!.y + 10);
    expect(top!.x, 'from the right').toBeGreaterThan(low!.x + 20);

    /* One undo step each. */
    await press(page, 'Control+z');
    expect(await direction(page)).toEqual(['Rotate all text 270°']);
    await press(page, 'Control+z');
    expect(await direction(page)).toEqual(['Horizontal']);
    expect(await savedXml(page)).not.toContain('textDirection');
});

test('several cells are turned at once and turned back', async ({ page }) => {
    await open(page);
    await dragCells(page, [0, 0], [1, 1]);
    await turn(page, 'Rotate all text 90°');
    expect((await savedXml(page)).match(/<w:textDirection w:val="tbRl"\/>/g)).toHaveLength(4);
    expect(await direction(page)).toEqual(['Rotate all text 90°']);
    /* A cell among them that runs another way: none is marked. */
    await clickCell(page, [0, 0]);
    await turn(page, 'Horizontal');
    await dragCells(page, [0, 0], [1, 1]);
    expect(await direction(page)).toEqual([]);
    await turn(page, 'Horizontal');
    expect(await savedXml(page)).not.toContain('textDirection');
});

test('the menu is a keyboard menu', async ({ page }) => {
    await open(page);
    await clickCell(page, [0, 1]);
    const button = await ribbonTool(page, 'Table', 'Text direction');
    await button.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('menuitemradio', { name: 'Horizontal' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await settle(page);
    expect(await savedXml(page)).toContain('<w:textDirection w:val="tbRl"/>');
});

for (const [way, toEnd, toStart] of [
    ['btLr', 'ArrowUp', 'ArrowDown'],
    ['tbRl', 'ArrowDown', 'ArrowUp'],
] as const) {
    test(`a click and the keys work in text that runs ${way}`, async ({ page }) => {
        await open(page, `<w:textDirection w:val="${way}"/>`);
        /* A click between two letters: typing goes there. */
        await clickAt(page, 6);
        await page.keyboard.type('X');
        await settle(page);
        expect(cellText(await savedXml(page))).toBe('Words Xthat run along the cell');
        await press(page, 'Control+z');

        /* The arrows point along the page. */
        await clickAt(page, 6);
        await press(page, toEnd);
        await press(page, toEnd);
        await press(page, toStart);
        await page.keyboard.type('Y');
        await settle(page);
        expect(cellText(await savedXml(page))).toBe('Words tYhat run along the cell');
        await press(page, 'Control+z');

        /* The mouse selects along the text: one tall box, and what is typed
         * takes its place. */
        const [from, to] = await caretRectsAt(page, [
            { steps: CELL, offset: 0 },
            { steps: CELL, offset: 5 },
        ]);
        await drag(page, middle(from!), middle(to!));
        const [box] = await selectionBoxes(page, 1);
        expect(box!.h).toBeGreaterThan(1.2 * box!.w);
        await page.keyboard.type('Letters');
        await settle(page);
        expect(cellText(await savedXml(page))).toBe('Letters that run along the cell');
    });
}

test('text that already runs that way gives no undo step', async ({ page }) => {
    await open(page);
    await clickCell(page, [0, 1]);
    await turn(page, 'Rotate all text 270°');
    await clickCell(page, [0, 0]);
    await turn(page, 'Horizontal');
    /* Ctrl+Z reaches the turn before it. */
    await press(page, 'Control+z');
    expect(await savedXml(page)).not.toContain('textDirection');
});
