import { expect, test, type Page } from '@playwright/test';
import { boot, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { clickCell, dragCells, press } from './helpers/cells';
import { block, caretRectsAt, inCell, openDocx, p } from './helpers/tables';

/* Issues #954 / #955 / #1067 - the lines and the fill of cells: "Cell borders"
 * on the Table tab and the box behind "Borders and Shading…". Real clicks; the
 * evidence is the page's own pixels, the saved file and what one Ctrl+Z
 * brings back. */

interface Box {
    x0: number;
    y0: number;
    x1: number;
    y1: number;
}

const LINE = 'w:val="single" w:sz="12" w:space="0" w:color="000000"';
const LINES = ['top', 'left', 'bottom', 'right', 'insideH', 'insideV']
    .map((side) => `<w:${side} ${LINE}/>`)
    .join('');
/** The room of a cell beside its text. */
const ROOM_TWIPS = 108;
const MARGINS = ['left', 'right']
    .map((side) => `<w:${side} w:w="${ROOM_TWIPS}" w:type="dxa"/>`)
    .join('');

/** 3 x 3 cells of 90 x 40 pt after one line of text. */
function grid(tblPr: string): string {
    const row = (r: number) =>
        `<w:tr><w:trPr><w:trHeight w:val="800" w:hRule="exact"/></w:trPr>${[0, 1, 2]
            .map((c) => `<w:tc><w:tcPr><w:tcW w:w="1800" w:type="dxa"/></w:tcPr>${p(`${r}${c}`)}</w:tc>`)
            .join('')}</w:tr>`;
    return (
        `<w:tbl><w:tblPr>${tblPr}<w:tblLayout w:type="fixed"/>` +
        `<w:tblCellMar>${MARGINS}</w:tblCellMar><w:tblLook w:val="0420" w:firstRow="1"/></w:tblPr>` +
        `<w:tblGrid>${'<w:gridCol w:w="1800"/>'.repeat(3)}</w:tblGrid>` +
        `${[0, 1, 2].map(row).join('')}</w:tbl>`
    );
}

async function open(page: Page, tblPr: string, styles?: string): Promise<void> {
    await boot(page);
    const body = `${p('before')}${grid(tblPr)}${p('after')}`;
    await openDocx(page, 'lines.docx', storedDocx(documentXml(body), styles));
}

/** Where cell `(row, col)` is on page 0, device px, from line to line. */
async function cellBox(page: Page, row: number, col: number): Promise<Box> {
    const [at] = await caretRectsAt(page, [{ steps: inCell(block(1), row, col) }]);
    const [top] = await caretRectsAt(page, [{ steps: inCell(block(1), 0, col) }]);
    const [below] = await caretRectsAt(page, [{ steps: inCell(block(1), 1, col) }]);
    const height = below!.y - top!.y;
    const perPoint = height / 40;
    const room = (ROOM_TWIPS / 20) * perPoint;
    const width = 90 * perPoint;
    const x0 = at!.x - room;
    return { x0, y0: at!.y, x1: x0 + width, y1: at!.y + height };
}

/** Is there ink within a few steps of the point, across (`x`) or down? A thin
 *  slanting line is spread over two pixels, both grey. */
async function ink(page: Page, x: number, y: number, along: 'x' | 'y'): Promise<boolean> {
    const near = Array.from({ length: 13 }, (_, i) => i - 6);
    const row = await pixels(
        page,
        near.map((d) => ({
            x: Math.round(along === 'x' ? x + d : x),
            y: Math.round(along === 'y' ? y + d : y),
        })),
    );
    return row.some((px) => px !== null && px[0] < 200);
}

const right = (page: Page, b: Box) => ink(page, b.x1, (b.y0 + 2 * b.y1) / 3, 'x');
const left = (page: Page, b: Box) => ink(page, b.x0, (b.y0 + 2 * b.y1) / 3, 'x');
const bottom = (page: Page, b: Box) => ink(page, (b.x0 + b.x1) / 2, b.y1, 'y');
/** On the line from corner to corner, three quarters of the way to the right. */
const down = (page: Page, b: Box) => ink(page, (b.x0 + 3 * b.x1) / 4, (b.y0 + 3 * b.y1) / 4, 'y');
const up = (page: Page, b: Box) => ink(page, (b.x0 + 3 * b.x1) / 4, (3 * b.y0 + b.y1) / 4, 'y');

const menuEntry = async (page: Page, name: string) => {
    await (await ribbonTool(page, 'Table', 'Cell borders')).click();
    return page.getByRole('menuitemcheckbox', { name, exact: true });
};

async function pick(page: Page, name: string): Promise<void> {
    await (await menuEntry(page, name)).click();
    await settle(page);
}

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Cell Properties' });

async function openDialog(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Table', 'Cell borders')).click();
    await page.getByRole('menuitem', { name: 'Borders and Shading…' }).click();
    await expect(dialog(page)).toBeVisible();
}

async function apply(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'Apply' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

const savedXml = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');

const LINED = `<w:tblBorders>${LINES}</w:tblBorders>`;

test('#954: a line switched off between two cells is gone from both, and one Ctrl+Z brings it back', async ({
    page,
}) => {
    await open(page, LINED);
    const middle = await cellBox(page, 1, 1);
    expect([await right(page, middle), await left(page, middle)]).toEqual([true, true]);

    await clickCell(page, [1, 1]);
    await openDialog(page);
    const edge = (name: string) => dialog(page).getByRole('button', { name: `${name} border` });
    await expect(edge('Right')).toHaveAttribute('aria-pressed', 'true');
    await edge('Right').click();
    await apply(page);
    expect(await right(page, middle)).toBe(false);
    expect([await left(page, middle), await bottom(page, middle)]).toEqual([true, true]);
    /* The line belongs to both cells, and both say it is gone. */
    const xml = await savedXml(page);
    expect(xml.match(/<w:tcBorders><w:right w:val="none"[^>]*\/><\/w:tcBorders>/g)).toHaveLength(1);
    expect(xml.match(/<w:tcBorders><w:left w:val="none"[^>]*\/><\/w:tcBorders>/g)).toHaveLength(1);

    /* The cell on the other side shows it, too. */
    await clickCell(page, [1, 2]);
    await openDialog(page);
    await expect(edge('Left')).toHaveAttribute('aria-pressed', 'false');
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();

    await press(page, 'Control+z');
    expect(await right(page, middle)).toBe(true);
    expect(await savedXml(page)).not.toContain('<w:tcBorders>');
});

test('#955: "No Color" takes the fill of the table style away', async ({ page }) => {
    const styles = stylesXml(
        '<w:style w:type="table" w:styleId="Head"><w:name w:val="Head"/>' +
            '<w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr><w:tcPr>' +
            '<w:shd w:val="clear" w:color="auto" w:fill="1F4E79"/></w:tcPr></w:tblStylePr></w:style>',
    );
    await open(page, '<w:tblStyle w:val="Head"/>', styles);
    const head = await cellBox(page, 0, 1);
    const ground = async (b: Box) =>
        (await pixels(page, [{ x: Math.round((b.x0 + b.x1) / 2), y: Math.round(b.y1 - 12) }]))[0];
    const BLUE = [0x1f, 0x4e, 0x79, 255];
    const WHITE = [255, 255, 255, 255];
    expect(await ground(head)).toEqual(BLUE);

    await clickCell(page, [0, 1]);
    await openDialog(page);
    const box = dialog(page).getByRole('textbox', { name: 'Shading', exact: true });
    await expect(box).toHaveValue('#1f4e79');
    const none = dialog(page).getByRole('button', { name: 'No Color' });
    await none.click();
    await expect(none).toHaveAttribute('aria-pressed', 'true');
    await apply(page);
    expect(await ground(head)).toEqual(WHITE);
    expect(await ground(await cellBox(page, 0, 2))).toEqual(BLUE);
    const xml = await savedXml(page);
    expect(xml.match(/<w:shd w:val="clear" w:color="auto" w:fill="auto"\/>/g)).toHaveLength(1);

    /* It opens as none, and the same again is no step of its own. */
    await clickCell(page, [0, 1]);
    await openDialog(page);
    await expect(box).toHaveValue('');
    await expect(none).toHaveAttribute('aria-pressed', 'true');
    await apply(page);
    await press(page, 'Control+z');
    expect(await ground(head)).toEqual(BLUE);
    expect(await savedXml(page)).not.toContain('<w:shd');
});

test('#1067: a line across a cell goes on and off in the menu, and the box has it', async ({
    page,
}) => {
    await open(page, LINED);
    const middle = await cellBox(page, 1, 1);
    await clickCell(page, [1, 1]);
    await expect(await menuEntry(page, 'Diagonal down border')).toHaveAttribute('aria-checked', 'false');
    await expect(page.getByRole('menuitemcheckbox', { name: 'All borders' })).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await page.keyboard.press('Escape');
    await pick(page, 'Diagonal down border');
    expect([await down(page, middle), await up(page, middle)]).toEqual([true, false]);
    expect(await savedXml(page)).toMatch(/<w:tcBorders><w:tl2br w:val="single"[^>]*\/><\/w:tcBorders>/);
    await expect(await menuEntry(page, 'Diagonal down border')).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('Escape');

    /* The box adds the other one, double and red. */
    await openDialog(page);
    const edge = (name: string) => dialog(page).getByRole('button', { name: `${name} border` });
    await expect(edge('Diagonal down')).toHaveAttribute('aria-pressed', 'true');
    await expect(edge('Diagonal up')).toHaveAttribute('aria-pressed', 'false');
    await dialog(page).getByLabel('Style').selectOption('Double');
    await edge('Diagonal up').click();
    await apply(page);
    expect([await down(page, middle), await up(page, middle)]).toEqual([true, true]);
    expect(await savedXml(page)).toContain('<w:tr2bl w:val="double"');

    /* Each was one step. */
    await press(page, 'Control+z');
    expect([await down(page, middle), await up(page, middle)]).toEqual([true, false]);
    await press(page, 'Control+z');
    expect([await down(page, middle), await up(page, middle)]).toEqual([false, false]);
    expect(await savedXml(page)).not.toContain('<w:tcBorders>');
});

test('"No border" and "All borders" act on the selected cells, their neighbours too', async ({
    page,
}) => {
    await open(page, LINED);
    const [first, second] = [await cellBox(page, 1, 0), await cellBox(page, 1, 1)];
    await dragCells(page, [1, 0], [1, 1]);
    await pick(page, 'No border');
    const lines = async () => [
        await left(page, first),
        await right(page, first),
        await right(page, second),
        await bottom(page, second),
    ];
    expect(await lines()).toEqual([false, false, false, false]);
    await expect(await menuEntry(page, 'No border')).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('Escape');
    await pick(page, 'All borders');
    expect(await lines()).toEqual([true, true, true, true]);
    await press(page, 'Control+z');
    expect(await lines()).toEqual([false, false, false, false]);
    await press(page, 'Control+z');
    expect(await lines()).toEqual([true, true, true, true]);
});

test('left is the left of the page in a right-to-left table', async ({ page }) => {
    await open(page, `<w:bidiVisual/>${LINED}`);
    const first = await cellBox(page, 1, 0);
    expect([await left(page, first), await right(page, first)]).toEqual([true, true]);
    await clickCell(page, [1, 0]);
    await pick(page, 'Left border');
    expect([await left(page, first), await right(page, first)]).toEqual([false, true]);
    await press(page, 'Control+z');
    expect(await left(page, first)).toBe(true);
});
